using System;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using Microsoft.Web.WebView2.Core;

namespace PhotoCraft.BrowserExperiment
{
    internal sealed partial class BrowserPanel
    {
        // Test only. A reserved HTTPS name is answered in memory. Neither a network
        // service nor an account is needed to exercise WebView2's real download pipeline.
        internal async Task<bool> SmokeDownloads()
        {
            if (!smoke || !await Start(false)) return false;
            const string url = "https://download-test.invalid/sample.png";
            var bytes = Convert.FromBase64String("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR42mNgAAIAAAUAAen63NgAAAAASUVORK5CYII=");
            var core = Current;
            folder = Path.Combine(Path.GetTempPath(), "photocraft-download-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(folder);
            core.AddWebResourceRequestedFilter(url, CoreWebView2WebResourceContext.All);
            core.WebResourceRequested += (_, e) =>
            {
                if (e.Request.Uri == url)
                    e.Response = environment.CreateWebResourceResponse(new MemoryStream(bytes), 200, "OK",
                        "Content-Type: image/png\r\nContent-Disposition: attachment; filename=sample.png");
            };
            try
            {
                string first = await DownloadFixture(core, url, false);
                string cancelled = await DownloadFixture(core, url, true);
                string retry = await DownloadFixture(core, url, false);
                return first != null && cancelled != null && retry != null && first != retry &&
                    Path.GetDirectoryName(first) == folder && Path.GetDirectoryName(retry) == folder &&
                    !File.Exists(cancelled) && File.ReadAllBytes(first).SequenceEqual(bytes) && File.ReadAllBytes(retry).SequenceEqual(bytes);
            }
            catch (IOException) { return false; }
            finally
            {
                try { Directory.Delete(folder, true); } catch (IOException) { }
            }
        }

        private static async Task<string> DownloadFixture(CoreWebView2 core, string url, bool cancel)
        {
            var finished = new TaskCompletionSource<string>(TaskCreationOptions.RunContinuationsAsynchronously);
            EventHandler<CoreWebView2DownloadStartingEventArgs> observe = (_, e) =>
            {
                // The production handler has already chosen its unique path.
                e.Handled = true;
                var target = e.ResultFilePath;
                var operation = e.DownloadOperation;
                EventHandler<object> changed = null;
                changed = (_, __) =>
                {
                    if (operation.State == CoreWebView2DownloadState.InProgress) return;
                    operation.StateChanged -= changed;
                    bool expected = cancel
                        ? operation.State == CoreWebView2DownloadState.Interrupted && operation.InterruptReason == CoreWebView2DownloadInterruptReason.UserCanceled
                        : operation.State == CoreWebView2DownloadState.Completed;
                    finished.TrySetResult(expected ? target : null);
                };
                operation.StateChanged += changed;
                if (cancel) e.Cancel = true;
            };
            core.DownloadStarting += observe;
            try
            {
                core.Navigate(url);
                return await Task.WhenAny(finished.Task, Task.Delay(12000)) == finished.Task ? await finished.Task : null;
            }
            finally { core.DownloadStarting -= observe; }
        }
    }
}
