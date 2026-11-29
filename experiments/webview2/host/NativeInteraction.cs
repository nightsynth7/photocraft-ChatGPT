using System;
using System.Linq;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Input;
using System.Windows.Threading;
using Forms = System.Windows.Forms;

namespace PhotoCraft.BrowserExperiment
{
    internal sealed partial class BrowserPanel
    {
        private IntPtr editorWindow, browserWindow;
        private ulong document;
        private uint clipboardSequence;
        private long lastBrowserFocus;
        private bool visible;

        [StructLayout(LayoutKind.Sequential)]
        private struct GuiThread
        {
            public uint Size, Flags;
            public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret;
            public int Left, Top, Right, Bottom;
        }

        [DllImport("user32.dll")] private static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] private static extern bool GetGUIThreadInfo(uint thread, ref GuiThread info);
        [DllImport("user32.dll")] private static extern bool IsChild(IntPtr parent, IntPtr child);
        [DllImport("user32.dll")] private static extern uint GetClipboardSequenceNumber();
        [DllImport("user32.dll")] private static extern IntPtr GetClipboardOwner();
        [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
        [DllImport("user32.dll")] private static extern bool IsClipboardFormatAvailable(uint format);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern uint RegisterClipboardFormat(string name);

        internal void ObserveClipboard(IntPtr editor, IntPtr browser)
        {
            editorWindow = editor;
            browserWindow = browser;
            clipboardSequence = GetClipboardSequenceNumber();
            clipboardTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(125) };
            clipboardTimer.Tick += (_, __) => CheckClipboard();
            clipboardTimer.Start();
        }

        private DispatcherTimer clipboardTimer;

        private bool BrowserFocused()
        {
            if (!visible || GetForegroundWindow() != editorWindow) return false;
            var info = new GuiThread { Size = (uint)Marshal.SizeOf(typeof(GuiThread)) };
            return GetGUIThreadInfo(0, ref info) &&
                (info.Focus == browserWindow || IsChild(browserWindow, info.Focus));
        }

        private void CheckClipboard()
        {
            long now = DateTime.UtcNow.Ticks;
            if (BrowserFocused()) lastBrowserFocus = now;
            uint next = GetClipboardSequenceNumber();
            if (next == clipboardSequence) return;
            clipboardSequence = next;
            if (document == 0 || environment == null || !visible || GetForegroundWindow() != editorWindow ||
                now - lastBrowserFocus > TimeSpan.TicksPerSecond || next == 0) return;
            if (!IsClipboardFormatAvailable(8) && !IsClipboardFormatAvailable(17) &&
                !IsClipboardFormatAvailable(RegisterClipboardFormat("PNG"))) return;
            GetWindowThreadProcessId(GetClipboardOwner(), out uint owner);
            if (owner == 0) return;
            try
            {
                if (!environment.GetProcessInfos().Any(p => p.ProcessId == owner)) return;
                Console.WriteLine($"image {document} {next}");
                Console.Out.Flush();
            }
            catch (InvalidOperationException) { /* Browser has shut down. */ }
            catch (COMException) { /* Browser process is restarting. */ }
        }

        internal void SetVisible(bool value)
        {
            visible = value;
            if (!visible) lastBrowserFocus = 0;
        }

        internal bool RunAction(string action)
        {
            if (action.StartsWith("document ", StringComparison.Ordinal))
            {
                if (ulong.TryParse(action.Substring(9), out ulong doc) && doc != document)
                {
                    document = doc;
                    lastBrowserFocus = 0;
                    clipboardSequence = GetClipboardSequenceNumber();
                }
                return true;
            }
            switch (action)
            {
                case "reload": Current?.Reload(); return true;
                case "home": Current?.Navigate(Program.Home); return true;
                case "back": if (Current?.CanGoBack == true) Current.GoBack(); else ClosePopup(); return true;
                case "close-tab": ClosePopup(); return true;
                case "mode-a": _ = Start(false); return true;
                case "mode-b": _ = Start(true); return true;
                case "paste":
                    if (visible && GetForegroundWindow() == editorWindow &&
                        Uri.TryCreate(Current?.Source, UriKind.Absolute, out var page) &&
                        page.Scheme == Uri.UriSchemeHttps && page.Host == "chatgpt.com" &&
                        tabs.LastOrDefault() is FrameworkElement view)
                    {
                        view.Focus();
                        // Give WPF and Chromium time to transfer focus. Send keys only within the still-active browser.
                        view.Dispatcher.BeginInvoke(new Action(() =>
                        {
                            if (!BrowserFocused() || Keyboard.Modifiers != ModifierKeys.None) return;
                            try { Forms.SendKeys.SendWait("^v"); }
                            catch (InvalidOperationException) { /* Focus changed before paste. */ }
                        }), DispatcherPriority.Input);
                    }
                    return true;
                default: return false;
            }
        }
    }
}
