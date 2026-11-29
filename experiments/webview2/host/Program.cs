using System;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Threading;

namespace PhotoCraft.BrowserExperiment
{
    internal static class Program
    {
        internal const string Home = "https://chatgpt.com/";
        internal const string RuntimeUrl = "https://developer.microsoft.com/microsoft-edge/webview2/";
        internal static readonly string Root = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "PhotoCraft-WebView2-PoC");

        [DllImport("user32.dll")] private static extern bool SetWindowPos(IntPtr window, IntPtr after,
            int x, int y, int width, int height, uint flags);
        [DllImport("user32.dll")] private static extern bool ShowWindow(IntPtr window, int command);
        [DllImport("user32.dll")] internal static extern bool IsWindow(IntPtr window);
        [DllImport("user32.dll")] internal static extern IntPtr GetParent(IntPtr window);

        [STAThread]
        static int Main(string[] args)
        {
            bool smoke = args.Length == 2 && args[0] == "--smoke" && (args[1] == "A" || args[1] == "B" || args[1] == "downloads");
            if (!smoke && (args.Length != 1 || !long.TryParse(args[0], out _))) return 2;
            var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
            // Only the CI harness owns a top-level *test parent*. The shipping path always
            // requires PhotoCraft's live parent HWND before a browser can be constructed.
            HwndSource testParent = smoke ? new HwndSource(new HwndSourceParameters("PoC CI parent", 640, 480)) : null;
            IntPtr parent = smoke ? testParent.Handle : new IntPtr(long.Parse(args[0], CultureInfo.InvariantCulture));
            if (!IsWindow(parent)) return 2;
            var parameters = new HwndSourceParameters("PhotoCraft WebView2 Dock", 640, 480)
            {
                ParentWindow = parent,
                WindowStyle = 0x40000000 | 0x02000000 | 0x04000000 // WS_CHILD / CLIPCHILDREN / CLIPSIBLINGS
            };
            using (testParent)
            using (var source = new HwndSource(parameters))
            using (var panel = new BrowserPanel(smoke))
            {
                if (GetParent(source.Handle) != parent) return 3;
                source.SizeToContent = SizeToContent.Manual;
                source.RootVisual = panel.RootVisual;
                source.Disposed += (_, __) => { if (!app.Dispatcher.HasShutdownStarted) app.Shutdown(); };
                var timeout = new DispatcherTimer { Interval = TimeSpan.FromSeconds(55) };
                if (smoke)
                {
                    SetWindowPos(source.Handle, IntPtr.Zero, 12, 18, 480, 350, 0x0050);
                    timeout.Tick += (_, __) => app.Shutdown(4);
                    timeout.Start();
                }
                app.Dispatcher.InvokeAsync(async () =>
                {
                    if (smoke)
                    {
                        bool ok = args[1] == "downloads" ? await panel.SmokeDownloads() : await panel.Smoke(args[1]);
                        panel.MarkSmoke(ok ? "checks passed" : "checks failed");
                        panel.Dispose();
                        panel.MarkSmoke("controllers disposed");
                        app.Shutdown(ok ? 0 : 5);
                    }
                    else await panel.StartInitial();
                });
                if (!smoke)
                {
                    panel.ObserveClipboard(parent, source.Handle);
                    _ = PumpGeometry(source, app, panel);
                }
                return app.Run();
            }
        }

        private static async Task PumpGeometry(HwndSource source, Application app, BrowserPanel panel)
        {
            // Read away from WPF's dispatcher, including the first read on a synchronous pipe.
            await Task.Run(async () =>
            {
                try
                {
                    using (var reader = new StreamReader(Console.OpenStandardInput()))
                    {
                        string line;
                        while ((line = await reader.ReadLineAsync().ConfigureAwait(false)) != null)
                        {
                            string command = line;
                            await app.Dispatcher.InvokeAsync(() =>
                            {
                                if (source.IsDisposed) return;
                                if (command == "hide") { panel.SetVisible(false); ShowWindow(source.Handle, 0); return; }
                                if (panel.RunAction(command)) return;
                                var parts = command.Split(' ');
                                if (parts.Length != 4 || !int.TryParse(parts[0], out int x) ||
                                    !int.TryParse(parts[1], out int y) || !int.TryParse(parts[2], out int w) ||
                                    !int.TryParse(parts[3], out int h) || w <= 0 || h <= 0) return;
                                // Physical parent-client pixels, without focus or activation changes.
                                SetWindowPos(source.Handle, IntPtr.Zero, x, y, w, h, 0x0050);
                                panel.SetVisible(true);
                            });
                        }
                    }
                }
                catch (IOException) { /* The editor closed its pipe. */ }
                finally
                {
                    if (!app.Dispatcher.HasShutdownStarted)
                        await app.Dispatcher.InvokeAsync(() => { panel.Dispose(); app.Shutdown(); });
                }
            });
        }
    }
}
