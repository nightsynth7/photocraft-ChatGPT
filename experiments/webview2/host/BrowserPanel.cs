using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.Wpf;
using Forms = System.Windows.Forms;

namespace PhotoCraft.BrowserExperiment
{
    internal sealed partial class BrowserPanel : IDisposable
    {
        internal readonly DockPanel RootVisual = new DockPanel();
        private readonly Grid content = new Grid();
        private readonly TextBlock state = new TextBlock { TextWrapping = TextWrapping.Wrap };
        private readonly TextBlock origin = new TextBlock { TextTrimming = TextTrimming.CharacterEllipsis };
        private readonly WrapPanel tools = new WrapPanel();
        private readonly List<IWebView2> tabs = new List<IWebView2>();
        private readonly HashSet<CoreWebView2DownloadOperation> downloads = new HashSet<CoreWebView2DownloadOperation>();
        private readonly bool smoke;
        private readonly string profile;
        private CoreWebView2Environment environment;
        private string folder = Path.Combine(Program.Root, "Downloads");
        private bool composition, busy, disposed;
        private long startupMs;
        private readonly string runnerMode = Environment.GetEnvironmentVariable("GITHUB_ACTIONS") == "true"
            ? Environment.GetEnvironmentVariable("PHOTOCRAFT_POC_TEST") : null;

        internal BrowserPanel(bool smoke)
        {
            this.smoke = smoke;
            profile = Path.Combine(Program.Root, smoke ? "RunnerProfile" : "WebView2Profile");
            var bar = new StackPanel();
            DockPanel.SetDock(bar, Dock.Top);
            RootVisual.Children.Add(bar);
            bar.Children.Add(tools);
            bar.Children.Add(origin);
            bar.Children.Add(state);
            RootVisual.Children.Add(content);
            Button("ChatGPT", () => { if (Current != null) Current.Navigate(Program.Home); });
            Button("Blank", () => Current?.Navigate("about:blank"));
            Button("Back", () => { if (Current?.CanGoBack == true) Current.GoBack(); else ClosePopup(); });
            Button("Close tab", ClosePopup);
            Button("Child HWND", async () => await Start(false));
            Button("Composition", async () => await Start(true));
            Button("Folder…", ChooseFolder);
            Button("Cancel downloads", () => { foreach (var op in downloads.ToArray()) op.Cancel(); });
            Button("Clear profile…", ClearProfile);
        }

        internal Task<bool> StartInitial() => Start(runnerMode == "composition-blank");

        private CoreWebView2 Current => tabs.LastOrDefault()?.CoreWebView2;
        private void Button(string label, Action action)
        {
            var button = new Button { Content = label, Margin = new Thickness(2), Padding = new Thickness(4, 1, 4, 1) };
            button.Click += (_, __) => action();
            tools.Children.Add(button);
        }

        private static bool Web(string url) =>
            Uri.TryCreate(url, UriKind.Absolute, out var uri) && uri.Scheme == Uri.UriSchemeHttps && string.IsNullOrEmpty(uri.UserInfo);

        private void ShowError(Exception error)
        {
            // Limit diagnostics to HRESULT; URLs and auth parameters can appear in exception messages.
            MarkSmoke($"controller error {error.GetType().Name} 0x{error.HResult:X8}");
            state.Text = $"Browser failed (0x{error.HResult:X8}). Select a mode to retry.";
        }

        internal async Task<bool> Start(bool useComposition)
        {
            if (busy || disposed) return false;
            if (downloads.Count != 0) { state.Text = "Finish or cancel the current downloads first."; return false; }
            busy = true;
            var clock = Stopwatch.StartNew();
            try
            {
                CloseAll();
                composition = useComposition;
                state.Text = "Starting WebView2…";
                if (environment == null)
                {
                    string programDir = AppDomain.CurrentDomain.BaseDirectory;
                    if (File.Exists(Path.Combine(programDir, "WebView2Loader.dll")))
                        CoreWebView2Environment.SetLoaderDllFolderPath(programDir);
                    if (string.IsNullOrEmpty(CoreWebView2Environment.GetAvailableBrowserVersionString()))
                        throw new WebView2RuntimeNotFoundException();
                    environment = await CoreWebView2Environment.CreateAsync(null, profile);
                }
                MarkSmoke("runtime " + environment.BrowserVersionString + ", creating " + (composition ? "composition" : "child") + " controller");
                var view = await AddTab();
                MarkSmoke("controller ready");
                var core = view.CoreWebView2;
                startupMs = clock.ElapsedMilliseconds;
                state.Text = $"{(composition ? "Composition" : "Child HWND")} · ready {startupMs} ms";
                if (!smoke)
                {
                    bool localTest = runnerMode == "blank" || runnerMode == "composition-blank";
                    var initialUrl = localTest ? "about:blank" : Program.Home;
                    if (localTest || runnerMode == "online")
                    {
                        var navigationClock = Stopwatch.StartNew();
                        ulong? navigationId = null;
                        EventHandler<CoreWebView2NavigationStartingEventArgs> starting = null;
                        starting = (_, e) =>
                        {
                            if (e.Uri != initialUrl) return;
                            navigationId = e.NavigationId;
                            core.NavigationStarting -= starting;
                        };
                        core.NavigationStarting += starting;
                        EventHandler<CoreWebView2NavigationCompletedEventArgs> completed = null;
                        completed = (_, e) =>
                        {
                            if (e.NavigationId != navigationId) return;
                            core.NavigationCompleted -= completed;
                            // The CI trace contains only the initial navigation's native counters.
                            var line = $"mode={(composition ? "B" : "A")} runtime={environment.BrowserVersionString} startup_ms={startupMs} " +
                                $"navigation_ms={navigationClock.ElapsedMilliseconds} http={e.HttpStatusCode} " +
                                $"success={e.IsSuccess} error={e.WebErrorStatus}";
                            try { File.WriteAllText(Path.Combine(Path.GetTempPath(), "photocraft-poc-" + runnerMode + ".txt"), line); }
                            catch (IOException) { }
                        };
                        core.NavigationCompleted += completed;
                    }
                    core.Navigate(initialUrl);
                }
                return true;
            }
            catch (WebView2RuntimeNotFoundException)
            {
                MarkSmoke("runtime missing");
                state.Text = "Microsoft Edge WebView2 Runtime is required.";
                if (!missingLink)
                {
                    Button("Microsoft Runtime download", () =>
                        Process.Start(new ProcessStartInfo(Program.RuntimeUrl) { UseShellExecute = true }));
                    missingLink = true;
                }
                return false;
            }
            catch (Exception ex) { if (!disposed) ShowError(ex); return false; }
            finally { busy = false; }
        }
        internal void MarkSmoke(string step)
        {
            if (smoke) File.AppendAllText(Path.Combine(Path.GetTempPath(), "photocraft-controller-test.txt"), step + Environment.NewLine);
        }
        private bool missingLink;

        private async Task<IWebView2> AddTab()
        {
            IWebView2 view = composition ? (IWebView2)new WebView2CompositionControl() : new WebView2();
            var element = (FrameworkElement)view;
            var previous = tabs.LastOrDefault();
            if (previous != null) ((FrameworkElement)previous).Visibility = Visibility.Hidden;
            tabs.Add(view);
            content.Children.Add(element);
            try
            {
                await view.EnsureCoreWebView2Async(environment);
                if (disposed || !tabs.Contains(view)) throw new OperationCanceledException();
                var core = view.CoreWebView2;
                core.Settings.IsPasswordAutosaveEnabled = false;
                core.Settings.IsGeneralAutofillEnabled = false;
                core.Settings.AreHostObjectsAllowed = false;
                core.Settings.IsWebMessageEnabled = false;
                core.Profile.DefaultDownloadFolderPath = folder;
                core.LaunchingExternalUriScheme += (_, e) => e.Cancel = true;
                var navClock = new Stopwatch();
                core.NavigationStarting += (_, e) =>
                {
                    if (e.Uri != "about:blank" && !Web(e.Uri)) { e.Cancel = true; return; }
                    navClock.Restart();
                    if (Current == core) origin.Text = e.Uri == "about:blank" ? "about:blank" : new Uri(e.Uri).GetLeftPart(UriPartial.Authority);
                };
                core.NavigationCompleted += (_, e) =>
                {
                    if (Current == core) state.Text = e.IsSuccess
                        ? $"{(composition ? "Composition" : "Child HWND")} · ready {startupMs} ms · navigation {navClock.ElapsedMilliseconds} ms"
                        : $"Navigation failed: {e.WebErrorStatus}";
                };
                core.NewWindowRequested += async (_, e) =>
                {
                    e.Handled = true;
                    if (!e.IsUserInitiated || busy || tabs.Count >= 4 || !(Web(e.Uri) || e.Uri == "about:blank" || e.Uri == "")) return;
                    var deferral = e.GetDeferral();
                    busy = true;
                    try { e.NewWindow = (await AddTab()).CoreWebView2; }
                    catch (Exception ex) { if (!disposed) ShowError(ex); }
                    finally { busy = false; deferral.Complete(); }
                };
                core.WindowCloseRequested += (_, __) => { if (Current == core) ClosePopup(); };
                core.ProcessFailed += (_, e) => state.Text = $"WebView2 process failed: {e.ProcessFailedKind}. Select a mode to restart.";
                core.DownloadStarting += OnDownload;
                return view;
            }
            catch
            {
                if (tabs.Contains(view)) Remove(view);
                if (previous != null && tabs.Contains(previous)) ((FrameworkElement)previous).Visibility = Visibility.Visible;
                throw;
            }
        }

        private void OnDownload(object sender, CoreWebView2DownloadStartingEventArgs e)
        {
            try
            {
                Directory.CreateDirectory(folder);
                var ext = Path.GetExtension(Path.GetFileName(e.ResultFilePath));
                if (ext.Length > 12 || !ext.Skip(1).All(char.IsLetterOrDigit)) ext = "";
                // Use an independent filename for every attempt. The download never opens a local file.
                var name = "download-" + Guid.NewGuid().ToString("N") + ext;
                e.ResultFilePath = Path.Combine(folder, name);
                var op = e.DownloadOperation;
                downloads.Add(op);
                state.Text = $"Downloading {name}";
                EventHandler<object> changed = null;
                changed = (_, __) =>
                {
                    if (op.State == CoreWebView2DownloadState.InProgress) return;
                    state.Text = op.State == CoreWebView2DownloadState.Completed
                        ? $"Saved {name} ({op.BytesReceived} bytes)"
                        : $"Stopped: {op.InterruptReason}";
                    op.StateChanged -= changed;
                    downloads.Remove(op);
                };
                op.StateChanged += changed;
            }
            catch (Exception ex) { e.Cancel = true; ShowError(ex); }
        }

        private void ChooseFolder()
        {
            using (var picker = new Forms.FolderBrowserDialog { SelectedPath = folder, Description = "Download folder for this experiment" })
            {
                if (picker.ShowDialog() != Forms.DialogResult.OK) return;
                folder = picker.SelectedPath;
                foreach (var view in tabs) if (view.CoreWebView2 != null) view.CoreWebView2.Profile.DefaultDownloadFolderPath = folder;
                state.Text = "Download folder selected.";
            }
        }

        private async void ClearProfile()
        {
            if (busy || Current == null || downloads.Count != 0) return;
            if (MessageBox.Show("Sign out and clear browsing data in the experiment profile?", "ChatGPT Browser",
                MessageBoxButton.YesNo, MessageBoxImage.Question, MessageBoxResult.No) != MessageBoxResult.Yes) return;
            busy = true;
            try
            {
                var ownProfile = Current.Profile;
                while (tabs.Count > 1) ClosePopup();
                // Leave the remote page before clearing so it cannot immediately recreate login state.
                var core = Current;
                var finished = new TaskCompletionSource<bool>();
                EventHandler<CoreWebView2NavigationCompletedEventArgs> onBlank = (_, e) =>
                {
                    if (core.Source == "about:blank" && e.IsSuccess) finished.TrySetResult(true);
                };
                core.NavigationCompleted += onBlank;
                try
                {
                    core.Navigate("about:blank");
                    if (await Task.WhenAny(finished.Task, Task.Delay(10000)) != finished.Task)
                        throw new TimeoutException();
                    await ownProfile.ClearBrowsingDataAsync();
                    state.Text = "Experiment browsing data cleared.";
                }
                finally { core.NavigationCompleted -= onBlank; }
            }
            catch (Exception ex) { if (!disposed) ShowError(ex); }
            finally { busy = false; }
        }

        private void Remove(IWebView2 view)
        {
            content.Children.Remove((FrameworkElement)view);
            tabs.Remove(view);
            ((IDisposable)view).Dispose();
        }
        private void ClosePopup()
        {
            if (tabs.Count < 2) return;
            Remove(tabs.Last());
            ((FrameworkElement)tabs.Last()).Visibility = Visibility.Visible;
            origin.Text = Web(Current.Source) ? new Uri(Current.Source).GetLeftPart(UriPartial.Authority) : "";
        }
        private void CloseAll() { while (tabs.Count > 0) Remove(tabs.Last()); }

        // Window/controller smoke on the runner. No ChatGPT input or authentication.
        internal async Task<bool> Smoke(string mode)
        {
            if (!await Start(mode == "B")) return false;
            var done = new TaskCompletionSource<bool>();
            Current.NavigationCompleted += (_, e) => done.TrySetResult(e.IsSuccess);
            Current.Navigate("about:blank");
            return await done.Task;
        }
        public void Dispose() { disposed = true; CloseAll(); }
    }
}
