using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using System.Xml;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

[assembly: AssemblyTitle("JRiver.Lyrics")]
[assembly: AssemblyProduct("JRiver.Lyrics")]
[assembly: AssemblyVersion("0.5.0.0")]
[assembly: AssemblyFileVersion("0.5.0.0")]
[assembly: AssemblyInformationalVersion("0.5.0")]
[assembly: ComVisible(true)]

namespace JRiver.Lyrics
{
    internal static class PluginLog
    {
        private const long MaxLogBytes = 64 * 1024;
        private static readonly object _lock = new object();
        private static bool _initialized = false;

        private static string LogPath()
        {
            return Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),
                "JRiver.Lyrics", "plugin.log");
        }

        internal static void Write(string msg)
        {
            if (string.IsNullOrEmpty(msg)) return;
            try
            {
                lock (_lock)
                {
                    string path = LogPath();
                    string dir = Path.GetDirectoryName(path);
                    if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
                    if (!_initialized)
                    {
                        _initialized = true;
                        if (File.Exists(path))
                        {
                            var fi = new FileInfo(path);
                            if (fi.Length > MaxLogBytes)
                            {
                                File.WriteAllText(path, string.Empty, Encoding.UTF8);
                            }
                        }
                    }
                    else if (File.Exists(path) && new FileInfo(path).Length > MaxLogBytes)
                    {
                        File.WriteAllText(path, "[truncated at 64KB]\r\n", Encoding.UTF8);
                    }
                    string line = string.Format("[{0:yyyy-MM-dd HH:mm:ss.fff}] {1}\r\n", DateTime.Now, msg);
                    File.AppendAllText(path, line, Encoding.UTF8);
                }
            }
            catch
            {
            }
        }
    }

    internal static class ComDispatch
    {
        internal static object Call(object target, string name, params object[] args)
        {
            if (target == null || string.IsNullOrEmpty(name)) return null;
            try
            {
                return target.GetType().InvokeMember(
                    name,
                    BindingFlags.InvokeMethod | BindingFlags.OptionalParamBinding,
                    null,
                    target,
                    args);
            }
            catch
            {
                try
                {
                    return target.GetType().InvokeMember(
                        name,
                        BindingFlags.GetProperty | BindingFlags.InvokeMethod | BindingFlags.OptionalParamBinding,
                        null,
                        target,
                        args);
                }
                catch
                {
                    return null;
                }
            }
        }

        internal static object GetProp(object target, string name, params object[] args)
        {
            if (target == null || string.IsNullOrEmpty(name)) return null;
            try
            {
                return target.GetType().InvokeMember(
                    name,
                    BindingFlags.GetProperty | BindingFlags.OptionalParamBinding,
                    null,
                    target,
                    args);
            }
            catch
            {
                try
                {
                    return target.GetType().InvokeMember(
                        name,
                        BindingFlags.GetProperty | BindingFlags.InvokeMethod | BindingFlags.OptionalParamBinding,
                        null,
                        target,
                        args);
                }
                catch
                {
                    return null;
                }
            }
        }

        internal static void SetProp(object target, string name, object value)
        {
            if (target == null || string.IsNullOrEmpty(name)) return;
            try
            {
                target.GetType().InvokeMember(
                    name,
                    BindingFlags.SetProperty,
                    null,
                    target,
                    new object[] { value });
            }
            catch
            {
            }
        }

        internal static string GetStr(object target, string name)
        {
            object v = GetProp(target, name);
            return v != null ? (Convert.ToString(v) ?? string.Empty) : string.Empty;
        }

        internal static int GetInt(object target, string name, int def)
        {
            object v = GetProp(target, name);
            if (v == null) return def;
            try
            {
                return Convert.ToInt32(v);
            }
            catch
            {
                return def;
            }
        }

        internal static long GetLong(object target, string name, long def)
        {
            object v = GetProp(target, name);
            if (v == null) return def;
            try
            {
                return Convert.ToInt64(v);
            }
            catch
            {
                return def;
            }
        }
    }

    internal static class NativeMethods
    {
        private const string CoreDllName = "jriver_lyrics_core.dll";
        private static bool _depsResolved = false;

        internal const int WM_HOTKEY = 0x0312;
        internal const uint MOD_ALT = 0x0001;
        internal const uint MOD_CONTROL = 0x0002;
        internal const uint MOD_NOREPEAT = 0x4000;

        internal const int WM_NCCALCSIZE = 0x0083;
        internal const int WM_NCHITTEST = 0x0084;
        internal const int WM_NCLBUTTONDOWN = 0x00A1;
        internal const int HTCAPTION = 2;
        internal const int HTLEFT = 10;
        internal const int HTRIGHT = 11;
        internal const int HTTOP = 12;
        internal const int HTTOPLEFT = 13;
        internal const int HTTOPRIGHT = 14;
        internal const int HTBOTTOM = 15;
        internal const int HTBOTTOMLEFT = 16;
        internal const int HTBOTTOMRIGHT = 17;

        internal const int DWMWA_USE_IMMERSIVE_DARK_MODE = 20;
        internal const int DWMWA_WINDOW_CORNER_PREFERENCE = 33;
        internal const int DWMWA_BORDER_COLOR = 34;
        internal const int DWMWCP_DONOTROUND = 1;
        internal const int DWMWCP_ROUND = 2;

        [StructLayout(LayoutKind.Sequential)]
        internal struct MARGINS
        {
            public int Left;
            public int Right;
            public int Top;
            public int Bottom;
        }

        [StructLayout(LayoutKind.Sequential)]
        internal struct RECT
        {
            public int Left;
            public int Top;
            public int Right;
            public int Bottom;
        }

        [StructLayout(LayoutKind.Sequential)]
        internal struct NCCALCSIZE_PARAMS
        {
            public RECT rgrc0;
            public RECT rgrc1;
            public RECT rgrc2;
            public IntPtr lppos;
        }

        [StructLayout(LayoutKind.Sequential)]
        internal struct MONITORINFO
        {
            public int cbSize;
            public RECT rcMonitor;
            public RECT rcWork;
            public int dwFlags;
        }

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        internal static extern bool ReleaseCapture();

        [DllImport("user32.dll")]
        internal static extern IntPtr SendMessage(IntPtr hWnd, int Msg, IntPtr wParam, IntPtr lParam);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        internal static extern bool IsZoomed(IntPtr hWnd);

        [DllImport("user32.dll")]
        internal static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint dwFlags);

        [DllImport("user32.dll", CharSet = CharSet.Auto)]
        [return: MarshalAs(UnmanagedType.Bool)]
        internal static extern bool GetMonitorInfo(IntPtr hMonitor, ref MONITORINFO lpmi);

        [DllImport("dwmapi.dll")]
        internal static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

        [DllImport("dwmapi.dll")]
        internal static extern int DwmExtendFrameIntoClientArea(IntPtr hwnd, ref MARGINS pMarInset);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr LoadLibrary(string lpFileName);

        [DllImport("user32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        internal static extern bool DestroyIcon(IntPtr hIcon);

        [DllImport("user32.dll")]
        internal static extern int GetSystemMetrics(int nIndex);

        [DllImport("user32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        internal static extern bool RegisterHotKey(IntPtr hWnd, int id, uint fsModifiers, uint vk);

        [DllImport("user32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        internal static extern bool UnregisterHotKey(IntPtr hWnd, int id);

        internal static string PluginDir()
        {
            string asmPath = typeof(NativeMethods).Assembly.Location;
            return Path.GetDirectoryName(asmPath) ?? AppDomain.CurrentDomain.BaseDirectory;
        }

        internal static void EnsureDependenciesResolved()
        {
            if (_depsResolved) return;
            _depsResolved = true;
            try
            {
                string dir = PluginDir();
                AppDomain.CurrentDomain.AssemblyResolve += delegate(object sender, ResolveEventArgs args)
                {
                    try
                    {
                        string simpleName = new AssemblyName(args.Name).Name;
                        string candidate = Path.Combine(dir, simpleName + ".dll");
                        if (File.Exists(candidate))
                        {
                            return Assembly.LoadFrom(candidate);
                        }
                    }
                    catch
                    {
                    }
                    return null;
                };

                string wv2Loader = Path.Combine(dir, "WebView2Loader.dll");
                if (File.Exists(wv2Loader))
                {
                    if (LoadLibrary(wv2Loader) == IntPtr.Zero)
                    {
                        PluginLog.Write("LoadLibrary failed for WebView2Loader.dll, win32=" + Marshal.GetLastWin32Error());
                    }
                }

                string coreDll = Path.Combine(dir, CoreDllName);
                if (File.Exists(coreDll))
                {
                    if (LoadLibrary(coreDll) == IntPtr.Zero)
                    {
                        PluginLog.Write("LoadLibrary failed for " + coreDll + ", win32=" + Marshal.GetLastWin32Error());
                    }
                }
                else
                {
                    PluginLog.Write("Missing native core DLL: " + coreDll);
                }
            }
            catch (Exception ex)
            {
                PluginLog.Write("EnsureDependenciesResolved() exception: " + ex);
            }
        }

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr jl_create(IntPtr hostHwnd, int width, int height);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_destroy(IntPtr handle);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_resize(IntPtr handle, int width, int height);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_set_track(IntPtr handle, byte[] jsonUtf8, int len);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_sync_playback(IntPtr handle, int state, long posMs, long durationMs);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_set_theme(IntPtr handle, uint bgRgb, uint fgRgb, uint accentRgb);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_toggle_desktop(IntPtr handle);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_set_desktop_locked(IntPtr handle, int locked);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_get_desktop_state(IntPtr handle, out int visible, out int locked);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_open_panel(IntPtr handle);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr jl_take_pending_tag_save(IntPtr handle, out int outFileKey);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr jl_get_ui_snapshot_json(IntPtr handle);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern IntPtr jl_get_search_results_json(IntPtr handle);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_handle_ui_command(IntPtr handle, byte[] jsonUtf8, int len);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_import_local_file(IntPtr handle, byte[] pathUtf8, int len);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int jl_get_standalone_topmost(IntPtr handle);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_set_plugin_enabled(IntPtr handle, int enabled);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int jl_get_plugin_enabled(IntPtr handle);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_set_smtc_only(IntPtr handle, int smtcOnly);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern int jl_get_smtc_only(IntPtr handle);

        [DllImport(CoreDllName, CallingConvention = CallingConvention.Cdecl)]
        internal static extern void jl_free_string(IntPtr ptr);

        internal static string TakeRustString(IntPtr ptr)
        {
            if (ptr == IntPtr.Zero) return string.Empty;
            try
            {
                int len = 0;
                while (Marshal.ReadByte(ptr, len) != 0) len++;
                if (len == 0) return string.Empty;
                byte[] buf = new byte[len];
                Marshal.Copy(ptr, buf, 0, len);
                return Encoding.UTF8.GetString(buf);
            }
            finally
            {
                jl_free_string(ptr);
            }
        }
    }

    internal interface IAmllHost : IDisposable
    {
        bool IsReady { get; }
        bool IsActive { get; }
        void PostJson(string json);
        void SetVisibleState(bool visible);
        void SetSuspended(bool suspended);
    }

    internal sealed class AmllWebHost : IAmllHost
    {
        private static Task<CoreWebView2Environment> _sharedEnvTask;
        private readonly WebView2 _webView;
        private readonly Func<string> _coverPathProvider;
        private readonly Action<IAmllHost, string> _onMessage;
        private readonly Action<IAmllHost> _onReady;
        private readonly bool _isStandalone;
        private bool _ready = false;
        private bool _disposed = false;
        private bool _isActive = false;
        private bool _suspended = false;
        private int _suspendSeq = 0;
        private bool _lastVisible = true;

        public bool IsReady
        {
            get { return _ready && !_disposed && _webView != null && _webView.CoreWebView2 != null; }
        }

        public bool IsActive
        {
            get { return _isActive && !_suspended && !_disposed; }
        }

        public AmllWebHost(
            Control parent,
            bool isStandalone,
            Func<string> coverPathProvider,
            Action<IAmllHost, string> onMessage,
            Action<IAmllHost> onReady)
        {
            _isStandalone = isStandalone;
            _coverPathProvider = coverPathProvider;
            _onMessage = onMessage;
            _onReady = onReady;

            _webView = new WebView2();
            _webView.Dock = DockStyle.Fill;
            _webView.DefaultBackgroundColor = Color.FromArgb(11, 14, 22);
            parent.Controls.Add(_webView);

            InitializeAsync();
        }

        private static Task<CoreWebView2Environment> GetSharedEnvironmentAsync()
        {
            if (_sharedEnvTask == null)
            {
                string userData = Path.Combine(
                    Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                    "JRiver.Lyrics", "WebView2");
                Directory.CreateDirectory(userData);
                _sharedEnvTask = CoreWebView2Environment.CreateAsync(null, userData);
            }
            return _sharedEnvTask;
        }

        private async void InitializeAsync()
        {
            try
            {
                CoreWebView2Environment env = await GetSharedEnvironmentAsync();
                if (_disposed) return;
                await _webView.EnsureCoreWebView2Async(env);
                if (_disposed) return;

                CoreWebView2 core = _webView.CoreWebView2;
                core.Settings.AreDefaultContextMenusEnabled = false;
                core.Settings.IsStatusBarEnabled = false;
                core.Settings.AreBrowserAcceleratorKeysEnabled = false;
                core.Settings.IsZoomControlEnabled = false;
                core.Settings.AreDevToolsEnabled = false;

                string uiDir = Path.Combine(NativeMethods.PluginDir(), "ui");
                core.SetVirtualHostNameToFolderMapping(
                    "ui.jriver.local",
                    uiDir,
                    CoreWebView2HostResourceAccessKind.Allow);

                core.AddWebResourceRequestedFilter(
                    "https://cover.jriver.local/*",
                    CoreWebView2WebResourceContext.All);

                core.WebResourceRequested += delegate(object sender, CoreWebView2WebResourceRequestedEventArgs args)
                {
                    try
                    {
                        string coverPath = _coverPathProvider != null ? _coverPathProvider() : string.Empty;
                        if (!string.IsNullOrEmpty(coverPath) && File.Exists(coverPath))
                        {
                            byte[] bytes = File.ReadAllBytes(coverPath);
                            string mime = DetectImageMime(bytes);
                            var ms = new MemoryStream(bytes);
                            args.Response = core.Environment.CreateWebResourceResponse(
                                ms, 200, "OK",
                                "Content-Type: " + mime + "\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store");
                        }
                        else
                        {
                            args.Response = core.Environment.CreateWebResourceResponse(
                                null, 204, "No Content",
                                "Access-Control-Allow-Origin: *\r\nCache-Control: no-store");
                        }
                    }
                    catch
                    {
                    }
                };

                core.WebMessageReceived += delegate(object sender, CoreWebView2WebMessageReceivedEventArgs args)
                {
                    if (_disposed) return;
                    string json = args.WebMessageAsJson;
                    if (!string.IsNullOrEmpty(json) && _onMessage != null)
                    {
                        _onMessage(this, json);
                    }
                };

                core.NavigationCompleted += delegate(object sender, CoreWebView2NavigationCompletedEventArgs args)
                {
                    if (_disposed) return;
                    if (args.IsSuccess)
                    {
                        _ready = true;
                        if (_suspended)
                        {
                            _isActive = false;
                            if (_webView != null) _webView.Visible = false;
                            SetVisibleState(false);
                            _suspendSeq++;
                            SuspendAfterDelayAsync(_suspendSeq);
                        }
                        else
                        {
                            _isActive = true;
                            if (_webView != null) _webView.Visible = true;
                            SetVisibleState(_lastVisible);
                            if (_onReady != null) _onReady(this);
                        }
                    }
                };

                core.Navigate(_isStandalone
                    ? "https://ui.jriver.local/index.html?standalone=1"
                    : "https://ui.jriver.local/index.html");
            }
            catch (Exception ex)
            {
                if (!_disposed && _webView != null && _webView.Parent != null)
                {
                    var lbl = new Label();
                    lbl.Dock = DockStyle.Fill;
                    lbl.ForeColor = Color.FromArgb(226, 232, 240);
                    lbl.BackColor = Color.FromArgb(14, 16, 22);
                    lbl.TextAlign = ContentAlignment.MiddleCenter;
                    lbl.Font = new Font("Microsoft YaHei UI", 11f);
                    lbl.Text = "WebView2 初始化失败（请确认系统已安装 Microsoft Edge WebView2 Runtime）\r\n" + ex.Message;
                    _webView.Visible = false;
                    _webView.Parent.Controls.Add(lbl);
                }
            }
        }

        private static string DetectImageMime(byte[] bytes)
        {
            if (bytes != null && bytes.Length >= 12)
            {
                if (bytes[0] == 0x89 && bytes[1] == 0x50 && bytes[2] == 0x4E && bytes[3] == 0x47)
                    return "image/png";
                if (bytes[0] == 0x52 && bytes[1] == 0x49 && bytes[2] == 0x46 && bytes[3] == 0x46
                    && bytes[8] == 0x57 && bytes[9] == 0x45 && bytes[10] == 0x42 && bytes[11] == 0x50)
                    return "image/webp";
            }
            return "image/jpeg";
        }

        public void PostJson(string json)
        {
            if (!IsReady || string.IsNullOrEmpty(json)) return;
            try
            {
                _webView.CoreWebView2.PostWebMessageAsJson(json);
            }
            catch
            {
            }
        }

        public void SetVisibleState(bool visible)
        {
            _lastVisible = visible;
            if (!IsReady) return;
            PostJson(visible ? "{\"type\":\"visibility\",\"visible\":true}" : "{\"type\":\"visibility\",\"visible\":false}");
        }

        public void SetSuspended(bool suspended)
        {
            if (_disposed || _webView == null) return;
            if (suspended)
            {
                bool wasActiveOrUnsub = _isActive || !_suspended;
                _isActive = false;
                _suspended = true;
                _suspendSeq++;
                int seq = _suspendSeq;
                if (wasActiveOrUnsub)
                {
                    SetVisibleState(false);
                }
                if (_webView.Visible) _webView.Visible = false;
                SuspendAfterDelayAsync(seq);
            }
            else
            {
                _suspendSeq++;
                _suspended = false;
                _isActive = true;
                if (!_webView.Visible) _webView.Visible = true;
                try
                {
                    if (_webView.CoreWebView2 != null)
                    {
                        _webView.CoreWebView2.Resume();
                    }
                }
                catch
                {
                }
                SetVisibleState(true);
            }
        }

        private async void SuspendAfterDelayAsync(int seq)
        {
            try
            {
                await Task.Delay(120);
                if (_disposed || seq != _suspendSeq || !_suspended) return;
                if (_webView == null || _webView.CoreWebView2 == null) return;
                await _webView.CoreWebView2.TrySuspendAsync();
            }
            catch
            {
            }
        }

        public void Dispose()
        {
            if (_disposed) return;
            _disposed = true;
            _ready = false;
            _isActive = false;
            _suspendSeq++;
            try
            {
                if (_webView != null)
                {
                    if (_webView.Parent != null) _webView.Parent.Controls.Remove(_webView);
                    _webView.Dispose();
                }
            }
            catch
            {
            }
        }
    }

    internal sealed class StandaloneAmllForm : Form
    {
        private bool _isFullscreen = false;
        private bool? _lastChromeFlat = null;
        private FormWindowState _savedState = FormWindowState.Normal;
        private Rectangle _savedBounds;
        private IAmllHost _host;
        private readonly Action _onStateChanged;

        public IAmllHost WebHost { get { return _host; } }
        public bool AllowRealClose { get; set; }

        public StandaloneAmllForm(
            bool initialTopMost,
            Func<string> coverPathProvider,
            Action<IAmllHost, string> onMessage,
            Action<IAmllHost> onReady,
            Action onStateChanged)
        {
            _onStateChanged = onStateChanged;
            AllowRealClose = false;
            this.Text = "JRiver 中文歌词";
            this.ControlBox = true;
            this.MaximizeBox = true;
            this.MinimizeBox = true;
            this.FormBorderStyle = FormBorderStyle.Sizable;
            this.BackColor = Color.FromArgb(11, 14, 22);
            this.Padding = new Padding(6);
            this.Size = new Size(960, 700);
            this.MinimumSize = new Size(420, 420);
            this.StartPosition = FormStartPosition.CenterScreen;
            this.KeyPreview = true;
            this.TopMost = initialTopMost;

            _host = new AmllWebHost(this, true, coverPathProvider, onMessage, onReady);

            this.KeyDown += delegate(object sender, KeyEventArgs e)
            {
                if (e.KeyCode == Keys.F11)
                {
                    ToggleFullscreen();
                    e.Handled = true;
                }
                else if (e.KeyCode == Keys.Escape && _isFullscreen)
                {
                    ToggleFullscreen();
                    e.Handled = true;
                }
            };
            this.Resize += delegate
            {
                UpdateFrameChrome(false);
                if (_onStateChanged != null) _onStateChanged();
            };
            this.VisibleChanged += delegate
            {
                if (_onStateChanged != null) _onStateChanged();
            };
        }

        protected override void OnFormClosing(FormClosingEventArgs e)
        {
            if (!AllowRealClose && e.CloseReason == CloseReason.UserClosing)
            {
                e.Cancel = true;
                this.Hide();
                if (_onStateChanged != null) _onStateChanged();
                return;
            }
            base.OnFormClosing(e);
        }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            UpdateFrameChrome(true);
        }

        private void UpdateFrameChrome(bool force)
        {
            if (!this.IsHandleCreated) return;
            bool flat = _isFullscreen || this.WindowState == FormWindowState.Maximized;
            if (!force && _lastChromeFlat.HasValue && _lastChromeFlat.Value == flat)
            {
                return;
            }
            _lastChromeFlat = flat;
            Padding targetPad = flat ? Padding.Empty : new Padding(6);
            if (this.Padding != targetPad) this.Padding = targetPad;
            try
            {
                int dark = 1;
                NativeMethods.DwmSetWindowAttribute(this.Handle, NativeMethods.DWMWA_USE_IMMERSIVE_DARK_MODE, ref dark, 4);
                int corner = flat ? NativeMethods.DWMWCP_DONOTROUND : NativeMethods.DWMWCP_ROUND;
                NativeMethods.DwmSetWindowAttribute(this.Handle, NativeMethods.DWMWA_WINDOW_CORNER_PREFERENCE, ref corner, 4);
                int borderColor = flat ? unchecked((int)0xFFFFFFFE) : 0x003D2D22;
                NativeMethods.DwmSetWindowAttribute(this.Handle, NativeMethods.DWMWA_BORDER_COLOR, ref borderColor, 4);
                var margins = new NativeMethods.MARGINS { Left = 0, Right = 0, Top = 0, Bottom = 1 };
                NativeMethods.DwmExtendFrameIntoClientArea(this.Handle, ref margins);
            }
            catch
            {
            }
        }

        private static IntPtr CursorScreenLParam()
        {
            Point pt = Cursor.Position;
            return (IntPtr)(((pt.Y & 0xFFFF) << 16) | (pt.X & 0xFFFF));
        }

        public void BeginDrag()
        {
            if (_isFullscreen || !this.IsHandleCreated) return;
            try
            {
                NativeMethods.ReleaseCapture();
                NativeMethods.SendMessage(this.Handle, NativeMethods.WM_NCLBUTTONDOWN, (IntPtr)NativeMethods.HTCAPTION, CursorScreenLParam());
            }
            catch
            {
            }
        }

        public void BeginResize(int hitTest)
        {
            if (_isFullscreen || this.WindowState != FormWindowState.Normal || !this.IsHandleCreated) return;
            if (hitTest < NativeMethods.HTLEFT || hitTest > NativeMethods.HTBOTTOMRIGHT) return;
            try
            {
                NativeMethods.ReleaseCapture();
                NativeMethods.SendMessage(this.Handle, NativeMethods.WM_NCLBUTTONDOWN, (IntPtr)hitTest, CursorScreenLParam());
            }
            catch
            {
            }
        }

        public void ToggleMaximizeRestore()
        {
            if (_isFullscreen)
            {
                ToggleFullscreen();
                return;
            }
            this.WindowState = (this.WindowState == FormWindowState.Maximized)
                ? FormWindowState.Normal
                : FormWindowState.Maximized;
            UpdateFrameChrome(true);
        }

        public void ToggleFullscreen()
        {
            if (!_isFullscreen)
            {
                _savedState = this.WindowState;
                _savedBounds = (this.WindowState == FormWindowState.Normal) ? this.Bounds : this.RestoreBounds;
                this.WindowState = FormWindowState.Normal;
                this.Bounds = Screen.FromControl(this).Bounds;
                _isFullscreen = true;
            }
            else
            {
                _isFullscreen = false;
                this.Bounds = _savedBounds;
                this.WindowState = _savedState;
            }
            UpdateFrameChrome(true);
        }

        protected override void WndProc(ref Message m)
        {
            if (m.Msg == NativeMethods.WM_NCCALCSIZE && m.WParam != IntPtr.Zero)
            {
                if (NativeMethods.IsZoomed(this.Handle) && !_isFullscreen)
                {
                    var nc = (NativeMethods.NCCALCSIZE_PARAMS)Marshal.PtrToStructure(m.LParam, typeof(NativeMethods.NCCALCSIZE_PARAMS));
                    IntPtr mon = NativeMethods.MonitorFromWindow(this.Handle, 2);
                    if (mon != IntPtr.Zero)
                    {
                        var mi = new NativeMethods.MONITORINFO();
                        mi.cbSize = Marshal.SizeOf(typeof(NativeMethods.MONITORINFO));
                        if (NativeMethods.GetMonitorInfo(mon, ref mi))
                        {
                            nc.rgrc0 = mi.rcWork;
                            Marshal.StructureToPtr(nc, m.LParam, false);
                        }
                    }
                }
                m.Result = IntPtr.Zero;
                return;
            }
            if (m.Msg == NativeMethods.WM_NCHITTEST)
            {
                base.WndProc(ref m);
                if (!_isFullscreen && this.WindowState == FormWindowState.Normal)
                {
                    long lp = m.LParam.ToInt64();
                    int x = unchecked((short)(lp & 0xFFFF));
                    int y = unchecked((short)((lp >> 16) & 0xFFFF));
                    Point pt = this.PointToClient(new Point(x, y));
                    const int grip = 8;
                    bool left = pt.X <= grip;
                    bool right = pt.X >= this.ClientSize.Width - grip;
                    bool top = pt.Y <= grip;
                    bool bottom = pt.Y >= this.ClientSize.Height - grip;
                    if (left && top) { m.Result = (IntPtr)NativeMethods.HTTOPLEFT; return; }
                    if (right && top) { m.Result = (IntPtr)NativeMethods.HTTOPRIGHT; return; }
                    if (left && bottom) { m.Result = (IntPtr)NativeMethods.HTBOTTOMLEFT; return; }
                    if (right && bottom) { m.Result = (IntPtr)NativeMethods.HTBOTTOMRIGHT; return; }
                    if (left) { m.Result = (IntPtr)NativeMethods.HTLEFT; return; }
                    if (right) { m.Result = (IntPtr)NativeMethods.HTRIGHT; return; }
                    if (top) { m.Result = (IntPtr)NativeMethods.HTTOP; return; }
                    if (bottom) { m.Result = (IntPtr)NativeMethods.HTBOTTOM; return; }
                }
                return;
            }
            base.WndProc(ref m);
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing && _host != null)
            {
                _host.Dispose();
                _host = null;
            }
            base.Dispose(disposing);
        }
    }

    [ProgId("JRiver.Lyrics.InterfacePlugin")]
    [Guid("A8F3D92E-4C6B-4E12-9B47-6A1E7D8C5031")]
    [ClassInterface(ClassInterfaceType.AutoDispatch)]
    [ComVisible(true)]
    public class LyricsPanelControl : UserControl
    {
        static LyricsPanelControl()
        {
            NativeMethods.EnsureDependenciesResolved();
        }

        private const int WM_LYRICS_HOST_ACTION = 0x8000 + 101;
        private const int HOST_ACTION_SEEK_MS = 1;
        private const int HOST_ACTION_SAVE_TAG = 2;
        private const int HOST_ACTION_PLAY_PAUSE = 3;
        private const int HOST_ACTION_PREV = 4;
        private const int HOST_ACTION_NEXT = 5;
        private const int HOST_ACTION_SYNC_NOW = 6;
        private const int HOST_ACTION_UI_DIRTY = 7;
        private const int HOST_ACTION_SEARCH_READY = 8;
        private const int HOST_ACTION_OPEN_PANEL = 9;
        private const int HOST_ACTION_OPEN_SEARCH = 10;
        private const int HOST_ACTION_PLAY = 11;
        private const int HOST_ACTION_PAUSE = 12;
        private const int HOST_ACTION_STOP = 13;

        private const int HOTKEY_TOGGLE_LOCK = 9001;
        private const int HOTKEY_TOGGLE_DESKTOP = 9002;

        private object _mc;
        private IntPtr _engine = IntPtr.Zero;
        private Timer _syncTimer;
        private int _lastFileKey = -1;
        private string _lastTrackIdentity = string.Empty;
        private string _currentCoverPath = string.Empty;
        private int _lastState = -1;
        private long _lastHostPosMs = -1;
        private long _lastDurMs = 0;
        private int _mcwsFailCount = 0;
        private string _workingMcwsPath = null;
        private long _nextMcwsRetryMs = 0;
        private long _lastFullPollMs = 0;
        private int _lastComState = -1;
        private int _lastComPosSec = -1;
        private bool _hotkeysRegistered = false;
        private bool _pendingOpenSearch = false;
        private bool _popupWasActive = false;
        private bool _embeddedWasActive = false;
        private bool _loggedFirstTrack = false;
        private bool _loggedComFallback = false;
        private bool _triedRotFallback = false;
        private bool _shuttingDown = false;

        private IAmllHost _embeddedHost;
        private Panel _embeddedPlaceholder;
        private StandaloneAmllForm _popupForm;
        private readonly List<IAmllHost> _hosts = new List<IAmllHost>();

        private NotifyIcon _trayIcon;
        private ContextMenuStrip _trayMenu;
        private ToolStripMenuItem _miPluginEnabled;
        private ToolStripMenuItem _miSmtcOnly;
        private ToolStripMenuItem _miOpenPanel;
        private ToolStripMenuItem _miDesktopToggle;
        private ToolStripMenuItem _miDesktopLock;
        private IntPtr _trayIconHandle = IntPtr.Zero;
        private bool _lastPluginEnabled = true;

        private readonly JavaScriptSerializer _json = new JavaScriptSerializer();

        public LyricsPanelControl()
        {
            PluginLog.Write(string.Format(
                "Plugin control created: arch={0}, clr={1}, dir={2}",
                IntPtr.Size == 8 ? "64-bit" : "32-bit",
                Environment.Version,
                NativeMethods.PluginDir()));

            this.BackColor = Color.FromArgb(14, 16, 22);
            this.Dock = DockStyle.Fill;

            SetupEmbeddedPlaceholder();

            _syncTimer = new Timer();
            _syncTimer.Interval = 250;
            _syncTimer.Tick += OnSyncTimerTick;

            SetupTrayIcon();
        }

        private void SetupEmbeddedPlaceholder()
        {
            _embeddedPlaceholder = new Panel();
            _embeddedPlaceholder.Dock = DockStyle.Fill;
            _embeddedPlaceholder.BackColor = Color.FromArgb(14, 16, 22);
            _embeddedPlaceholder.Visible = false;

            var tbl = new TableLayoutPanel();
            tbl.Dock = DockStyle.Fill;
            tbl.ColumnCount = 1;
            tbl.RowCount = 4;
            tbl.BackColor = Color.Transparent;
            tbl.RowStyles.Add(new RowStyle(SizeType.Percent, 50f));
            tbl.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            tbl.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            tbl.RowStyles.Add(new RowStyle(SizeType.Percent, 50f));

            var lbl = new Label();
            lbl.AutoSize = true;
            lbl.Anchor = AnchorStyles.None;
            lbl.ForeColor = Color.FromArgb(206, 218, 236);
            lbl.Font = new Font("Microsoft YaHei UI", 10.5f);
            lbl.Text = "已在独立沉浸窗中显示";
            lbl.Margin = new Padding(0, 0, 0, 12);

            var btnBack = new Button();
            btnBack.AutoSize = true;
            btnBack.Anchor = AnchorStyles.None;
            btnBack.FlatStyle = FlatStyle.Flat;
            btnBack.FlatAppearance.BorderColor = Color.FromArgb(92, 225, 230);
            btnBack.FlatAppearance.BorderSize = 1;
            btnBack.BackColor = Color.FromArgb(24, 34, 48);
            btnBack.ForeColor = Color.FromArgb(236, 244, 255);
            btnBack.Font = new Font("Microsoft YaHei UI", 9.5f);
            btnBack.Padding = new Padding(12, 4, 12, 4);
            btnBack.Text = "切回内嵌显示";
            btnBack.Cursor = Cursors.Hand;
            btnBack.Click += delegate
            {
                if (_popupForm != null && !_popupForm.IsDisposed)
                {
                    _popupForm.Hide();
                }
                ReconcileActiveHosts();
            };

            tbl.Controls.Add(lbl, 0, 1);
            tbl.Controls.Add(btnBack, 0, 2);
            _embeddedPlaceholder.Controls.Add(tbl);
            this.Controls.Add(_embeddedPlaceholder);
        }

        private static GraphicsPath CreateRoundedRectPath(RectangleF r, float radius)
        {
            float d = Math.Min(radius * 2f, Math.Min(r.Width, r.Height));
            var path = new GraphicsPath();
            if (d <= 0.5f)
            {
                path.AddRectangle(r);
                return path;
            }
            path.AddArc(r.X, r.Y, d, d, 180, 90);
            path.AddArc(r.Right - d, r.Y, d, d, 270, 90);
            path.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
            path.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
            path.CloseFigure();
            return path;
        }

        private void SetupTrayIcon()
        {
            try
            {
                int smW = NativeMethods.GetSystemMetrics(49);
                int smH = NativeMethods.GetSystemMetrics(50);
                int iconSize = Math.Max(32, Math.Min(64, Math.Max(smW, smH)));

                using (var bmp = new Bitmap(iconSize, iconSize, System.Drawing.Imaging.PixelFormat.Format32bppArgb))
                using (var g = Graphics.FromImage(bmp))
                {
                    g.SmoothingMode = SmoothingMode.HighQuality;
                    g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                    g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                    g.Clear(Color.Transparent);

                    float s = iconSize;
                    var cardRect = new RectangleF(s * 0.06f, s * 0.06f, s * 0.88f, s * 0.88f);
                    using (var cardPath = CreateRoundedRectPath(cardRect, s * 0.24f))
                    using (var bgGrad = new LinearGradientBrush(
                        cardRect,
                        Color.FromArgb(255, 21, 31, 48),
                        Color.FromArgb(255, 11, 18, 30),
                        LinearGradientMode.ForwardDiagonal))
                    using (var rimPen = new Pen(Color.FromArgb(210, 86, 216, 232), Math.Max(1.2f, s * 0.045f)))
                    {
                        g.FillPath(bgGrad, cardPath);
                        g.DrawPath(rimPen, cardPath);
                    }

                    float barX = s * 0.24f;
                    float barH = Math.Max(2.2f, s * 0.095f);
                    using (var barPath0 = CreateRoundedRectPath(new RectangleF(barX, s * 0.27f, s * 0.52f, barH), barH * 0.5f))
                    using (var accentBrush = new LinearGradientBrush(
                        new PointF(barX, 0),
                        new PointF(barX + s * 0.52f, 0),
                        Color.FromArgb(255, 92, 225, 230),
                        Color.FromArgb(255, 56, 189, 248)))
                    {
                        g.FillPath(accentBrush, barPath0);
                    }

                    using (var lightBrush = new SolidBrush(Color.FromArgb(238, 241, 245, 252)))
                    using (var dimBrush = new SolidBrush(Color.FromArgb(175, 186, 204, 226)))
                    using (var barPath1 = CreateRoundedRectPath(new RectangleF(barX, s * 0.455f, s * 0.36f, barH), barH * 0.5f))
                    using (var barPath2 = CreateRoundedRectPath(new RectangleF(barX, s * 0.64f, s * 0.46f, barH), barH * 0.5f))
                    {
                        g.FillPath(lightBrush, barPath1);
                        g.FillPath(dimBrush, barPath2);
                    }

                    float dotD = Math.Max(3.0f, s * 0.135f);
                    using (var dotBrush = new SolidBrush(Color.FromArgb(255, 92, 225, 230)))
                    {
                        g.FillEllipse(dotBrush, s * 0.65f, s * 0.455f + (barH - dotD) * 0.5f, dotD, dotD);
                    }

                    _trayIconHandle = bmp.GetHicon();
                }

                _trayMenu = new ContextMenuStrip();
                _miPluginEnabled = new ToolStripMenuItem("启用歌词插件功能");
                _miPluginEnabled.Click += delegate
                {
                    if (_engine != IntPtr.Zero)
                    {
                        bool next = !IsPluginEnabled();
                        NativeMethods.jl_set_plugin_enabled(_engine, next ? 1 : 0);
                        SyncPluginEnabledState();
                    }
                };

                _miSmtcOnly = new ToolStripMenuItem("仅保留 SMTC 系统广播");
                _miSmtcOnly.Click += delegate
                {
                    if (_engine != IntPtr.Zero)
                    {
                        bool next = !IsSmtcOnly();
                        NativeMethods.jl_set_smtc_only(_engine, next ? 1 : 0);
                        SyncPluginEnabledState();
                    }
                };

                _miOpenPanel = new ToolStripMenuItem("打开沉浸歌词窗");
                _miOpenPanel.Font = new Font(_trayMenu.Font, FontStyle.Bold);
                _miOpenPanel.Click += delegate { OpenStandalonePanel(false); };

                _miDesktopToggle = new ToolStripMenuItem("显示桌面歌词");
                _miDesktopToggle.Click += delegate
                {
                    if (_engine != IntPtr.Zero && IsPluginEnabled() && !IsSmtcOnly()) NativeMethods.jl_toggle_desktop(_engine);
                };

                _miDesktopLock = new ToolStripMenuItem("锁定桌面歌词（鼠标穿透）");
                _miDesktopLock.Click += delegate
                {
                    if (_engine != IntPtr.Zero && IsPluginEnabled() && !IsSmtcOnly())
                    {
                        int vis;
                        int locked;
                        NativeMethods.jl_get_desktop_state(_engine, out vis, out locked);
                        NativeMethods.jl_set_desktop_locked(_engine, locked == 0 ? 1 : 0);
                    }
                };

                var miShowMc = new ToolStripMenuItem("显示 JRiver 主窗口");
                miShowMc.Click += delegate
                {
                    try { if (_mc != null) ComDispatch.Call(_mc, "ShowProgram", 1); } catch { }
                };

                _trayMenu.Items.Add(_miPluginEnabled);
                _trayMenu.Items.Add(_miSmtcOnly);
                _trayMenu.Items.Add(_miOpenPanel);
                _trayMenu.Items.Add(new ToolStripSeparator());
                _trayMenu.Items.Add(_miDesktopToggle);
                _trayMenu.Items.Add(_miDesktopLock);
                _trayMenu.Items.Add(new ToolStripSeparator());
                _trayMenu.Items.Add(miShowMc);
                _trayMenu.Opening += delegate
                {
                    bool enabled = IsPluginEnabled();
                    bool smtcOnly = IsSmtcOnly();
                    if (_miPluginEnabled != null) _miPluginEnabled.Checked = enabled;
                    if (_miSmtcOnly != null)
                    {
                        _miSmtcOnly.Enabled = enabled;
                        _miSmtcOnly.Checked = smtcOnly;
                    }
                    _miDesktopToggle.Enabled = enabled && !smtcOnly;
                    _miDesktopLock.Enabled = enabled && !smtcOnly;
                    if (_engine != IntPtr.Zero)
                    {
                        int vis;
                        int locked;
                        NativeMethods.jl_get_desktop_state(_engine, out vis, out locked);
                        _miDesktopToggle.Checked = enabled && !smtcOnly && (vis != 0);
                        _miDesktopLock.Checked = (locked != 0);
                    }
                };

                _trayIcon = new NotifyIcon();
                _trayIcon.Icon = Icon.FromHandle(_trayIconHandle);
                _trayIcon.Text = "JRiver 中文歌词 (AMLL)";
                _trayIcon.ContextMenuStrip = _trayMenu;
                _trayIcon.DoubleClick += delegate { OpenStandalonePanel(false); };
                _trayIcon.Visible = true;
            }
            catch
            {
            }
        }

        [ComVisible(true)]
        public void Init(object mediaCenterReference)
        {
            try
            {
                _mc = mediaCenterReference;
                string refInfo = _mc == null
                    ? "<null>"
                    : string.Format("{0} (ComObject={1})", _mc.GetType().FullName, Marshal.IsComObject(_mc));
                PluginLog.Write("Init() invoked with mediaCenterReference=" + refInfo);
                TryEnsureEngineAndSync();
            }
            catch (Exception ex)
            {
                PluginLog.Write("Init() exception: " + ex);
            }
        }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            try
            {
                RegisterGlobalHotkeys();
                TryEnsureEngineAndSync();
                ReconcileActiveHosts();
            }
            catch
            {
            }
        }

        protected override void OnVisibleChanged(EventArgs e)
        {
            base.OnVisibleChanged(e);
            if (!_shuttingDown) ReconcileActiveHosts();
        }

        protected override void OnResize(EventArgs e)
        {
            base.OnResize(e);
            if (_shuttingDown) return;
            if (_engine != IntPtr.Zero)
            {
                NativeMethods.jl_resize(_engine, Math.Max(1, this.ClientSize.Width), Math.Max(1, this.ClientSize.Height));
            }
            ReconcileActiveHosts();
        }

        protected override void OnHandleDestroyed(EventArgs e)
        {
            ShutdownPlugin("OnHandleDestroyed");
            base.OnHandleDestroyed(e);
        }

        private void EnsureEmbeddedWebHost()
        {
            if (_shuttingDown || _embeddedHost != null) return;
            _embeddedHost = CreateAmllHost(this);
            _hosts.Add(_embeddedHost);
        }

        private IAmllHost CreateAmllHost(Control parent)
        {
            return new AmllWebHost(
                parent,
                false,
                delegate { return _currentCoverPath; },
                OnWebMessageFromHost,
                delegate(IAmllHost h) { PushSnapshotToHost(h); });
        }

        private void ReconcileActiveHosts()
        {
            if (_shuttingDown || this.IsDisposed) return;
            try
            {
                bool popupActive = _popupForm != null
                    && !_popupForm.IsDisposed
                    && _popupForm.Visible
                    && _popupForm.WindowState != FormWindowState.Minimized;

                bool embeddedCanShow = this.IsHandleCreated
                    && this.Visible
                    && this.ClientSize.Width > 20
                    && this.ClientSize.Height > 20;

                if (popupActive)
                {
                    if (_popupForm.WebHost != null)
                    {
                        _popupForm.WebHost.SetSuspended(false);
                        if (!_popupWasActive)
                        {
                            PushSnapshotToHost(_popupForm.WebHost);
                        }
                    }
                    if (_embeddedHost != null)
                    {
                        _embeddedHost.SetSuspended(true);
                    }
                    if (_embeddedPlaceholder != null)
                    {
                        _embeddedPlaceholder.Visible = true;
                        _embeddedPlaceholder.BringToFront();
                    }
                    _popupWasActive = true;
                    _embeddedWasActive = false;
                }
                else
                {
                    if (_embeddedPlaceholder != null && _embeddedPlaceholder.Visible)
                    {
                        _embeddedPlaceholder.Visible = false;
                    }
                    if (_popupForm != null && !_popupForm.IsDisposed && _popupForm.WebHost != null)
                    {
                        _popupForm.WebHost.SetSuspended(true);
                    }
                    _popupWasActive = false;

                    if (embeddedCanShow)
                    {
                        EnsureEmbeddedWebHost();
                        _embeddedHost.SetSuspended(false);
                        if (!_embeddedWasActive)
                        {
                            PushSnapshotToHost(_embeddedHost);
                        }
                        _embeddedWasActive = true;
                    }
                    else
                    {
                        if (_embeddedHost != null)
                        {
                            _embeddedHost.SetSuspended(true);
                        }
                        _embeddedWasActive = false;
                    }
                }
            }
            catch
            {
            }
        }

        private void SyncPopupTopMost()
        {
            if (_popupForm != null && !_popupForm.IsDisposed && _engine != IntPtr.Zero)
            {
                bool on = NativeMethods.jl_get_standalone_topmost(_engine) != 0;
                if (_popupForm.TopMost != on) _popupForm.TopMost = on;
            }
        }

        private void OpenStandalonePanel(bool openSearchDrawer)
        {
            try
            {
                if (openSearchDrawer) _pendingOpenSearch = true;
                if (_popupForm == null || _popupForm.IsDisposed)
                {
                    bool initialTopMost = (_engine != IntPtr.Zero) && (NativeMethods.jl_get_standalone_topmost(_engine) != 0);
                    _popupForm = new StandaloneAmllForm(
                        initialTopMost,
                        delegate { return _currentCoverPath; },
                        OnWebMessageFromHost,
                        delegate(IAmllHost h)
                        {
                            ReconcileActiveHosts();
                            PushSnapshotToHost(h);
                            if (_pendingOpenSearch && h.IsActive && h.IsReady)
                            {
                                _pendingOpenSearch = false;
                                h.PostJson("{\"type\":\"open_search\"}");
                            }
                        },
                        delegate { ReconcileActiveHosts(); });
                    IAmllHost hostRef = _popupForm.WebHost;
                    if (hostRef != null) _hosts.Add(hostRef);
                    _popupForm.FormClosed += delegate
                    {
                        if (hostRef != null) _hosts.Remove(hostRef);
                        _popupForm = null;
                        ReconcileActiveHosts();
                    };
                    _popupForm.Show();
                    ReconcileActiveHosts();
                }
                else
                {
                    if (!_popupForm.Visible) _popupForm.Show();
                    if (_popupForm.WindowState == FormWindowState.Minimized)
                        _popupForm.WindowState = FormWindowState.Normal;
                    SyncPopupTopMost();
                    ReconcileActiveHosts();
                    _popupForm.Activate();
                    if (_pendingOpenSearch && _popupForm.WebHost != null && _popupForm.WebHost.IsReady && _popupForm.WebHost.IsActive)
                    {
                        _pendingOpenSearch = false;
                        _popupForm.WebHost.PostJson("{\"type\":\"open_search\"}");
                    }
                }
            }
            catch
            {
            }
        }

        private void OnWebMessageFromHost(IAmllHost sourceHost, string json)
        {
            if (string.IsNullOrEmpty(json)) return;
            try
            {
                Dictionary<string, object> obj = _json.Deserialize<Dictionary<string, object>>(json);
                if (obj != null && obj.ContainsKey("action"))
                {
                    string action = Convert.ToString(obj["action"]);
                    if (action == "ready")
                    {
                        PushSnapshotToHost(sourceHost);
                        return;
                    }
                    if (action == "open_standalone")
                    {
                        OpenStandalonePanel(false);
                        return;
                    }
                    if (action == "drag_window")
                    {
                        if (_popupForm != null && !_popupForm.IsDisposed && _popupForm.WebHost == sourceHost)
                        {
                            _popupForm.BeginDrag();
                        }
                        return;
                    }
                    if (action == "resize_window")
                    {
                        if (_popupForm != null && !_popupForm.IsDisposed && _popupForm.WebHost == sourceHost && obj.ContainsKey("edge"))
                        {
                            int edge = 0;
                            try { edge = Convert.ToInt32(obj["edge"]); } catch { }
                            _popupForm.BeginResize(edge);
                        }
                        return;
                    }
                    if (action == "win_minimize")
                    {
                        if (_popupForm != null && !_popupForm.IsDisposed)
                        {
                            _popupForm.WindowState = FormWindowState.Minimized;
                        }
                        return;
                    }
                    if (action == "win_maximize")
                    {
                        if (_popupForm != null && !_popupForm.IsDisposed)
                        {
                            _popupForm.ToggleMaximizeRestore();
                        }
                        return;
                    }
                    if (action == "win_close")
                    {
                        if (_popupForm != null && !_popupForm.IsDisposed)
                        {
                            _popupForm.Hide();
                            ReconcileActiveHosts();
                        }
                        return;
                    }
                    if (action == "toggle_fullscreen")
                    {
                        if (_popupForm != null && !_popupForm.IsDisposed && _popupForm.WebHost == sourceHost)
                        {
                            _popupForm.ToggleFullscreen();
                        }
                        else
                        {
                            OpenStandalonePanel(false);
                            if (_popupForm != null && !_popupForm.IsDisposed) _popupForm.ToggleFullscreen();
                        }
                        return;
                    }
                    if (action == "import_local")
                    {
                        ShowImportLocalDialog();
                        return;
                    }
                }
            }
            catch
            {
            }

            if (_engine != IntPtr.Zero)
            {
                byte[] utf8 = Encoding.UTF8.GetBytes(json);
                NativeMethods.jl_handle_ui_command(_engine, utf8, utf8.Length);
            }
        }

        private void ShowImportLocalDialog()
        {
            if (_engine == IntPtr.Zero) return;
            try
            {
                using (var dlg = new OpenFileDialog())
                {
                    dlg.Title = "导入本地歌词 (.lrc / .ttml / .txt)";
                    dlg.Filter = "歌词文件 (*.lrc;*.ttml;*.txt)|*.lrc;*.ttml;*.txt|所有文件 (*.*)|*.*";
                    dlg.RestoreDirectory = true;
                    if (dlg.ShowDialog() == DialogResult.OK && !string.IsNullOrEmpty(dlg.FileName))
                    {
                        byte[] utf8 = Encoding.UTF8.GetBytes(dlg.FileName);
                        NativeMethods.jl_import_local_file(_engine, utf8, utf8.Length);
                    }
                }
            }
            catch
            {
            }
        }

        private bool HasAnyActiveReadyHost()
        {
            for (int i = 0; i < _hosts.Count; i++)
            {
                IAmllHost h = _hosts[i];
                if (h != null && h.IsActive && h.IsReady) return true;
            }
            return false;
        }

        private void BroadcastJson(string json)
        {
            if (string.IsNullOrEmpty(json)) return;
            for (int i = 0; i < _hosts.Count; i++)
            {
                IAmllHost h = _hosts[i];
                if (h != null && h.IsActive && h.IsReady) h.PostJson(json);
            }
        }

        private void PushSnapshotToHost(IAmllHost host)
        {
            if (_engine == IntPtr.Zero || host == null || !host.IsActive || !host.IsReady) return;
            string snap = NativeMethods.TakeRustString(NativeMethods.jl_get_ui_snapshot_json(_engine));
            if (!string.IsNullOrEmpty(snap)) host.PostJson(snap);
        }

        private void BroadcastSnapshot()
        {
            if (_engine == IntPtr.Zero) return;
            SyncPopupTopMost();
            if (!HasAnyActiveReadyHost()) return;
            string snap = NativeMethods.TakeRustString(NativeMethods.jl_get_ui_snapshot_json(_engine));
            BroadcastJson(snap);
        }

        private void BroadcastSearchResults()
        {
            if (_engine == IntPtr.Zero || !HasAnyActiveReadyHost()) return;
            string res = NativeMethods.TakeRustString(NativeMethods.jl_get_search_results_json(_engine));
            BroadcastJson(res);
        }

        private void BroadcastClock(int state, long posMs, long durMs, bool isSeek)
        {
            if (!HasAnyActiveReadyHost()) return;
            string msg = string.Format(
                "{{\"type\":\"clock\",\"state\":{0},\"posMs\":{1},\"durationMs\":{2},\"isSeek\":{3}}}",
                state, posMs, durMs, isSeek ? "true" : "false");
            BroadcastJson(msg);
        }

        private void RegisterGlobalHotkeys()
        {
            if (_hotkeysRegistered || !this.IsHandleCreated) return;
            try
            {
                NativeMethods.RegisterHotKey(
                    this.Handle,
                    HOTKEY_TOGGLE_LOCK,
                    NativeMethods.MOD_CONTROL | NativeMethods.MOD_ALT | NativeMethods.MOD_NOREPEAT,
                    (uint)'L');
                NativeMethods.RegisterHotKey(
                    this.Handle,
                    HOTKEY_TOGGLE_DESKTOP,
                    NativeMethods.MOD_CONTROL | NativeMethods.MOD_ALT | NativeMethods.MOD_NOREPEAT,
                    (uint)'D');
                _hotkeysRegistered = true;
            }
            catch
            {
            }
        }

        private void TryEnsureEngineAndSync()
        {
            try
            {
                if (_engine == IntPtr.Zero && this.IsHandleCreated)
                {
                    NativeMethods.EnsureDependenciesResolved();
                    _engine = NativeMethods.jl_create(
                        this.Handle,
                        Math.Max(1, this.ClientSize.Width),
                        Math.Max(1, this.ClientSize.Height));
                    PluginLog.Write("Rust engine created: handle=0x" + _engine.ToInt64().ToString("X"));
                }

                if (_engine != IntPtr.Zero)
                {
                    _lastPluginEnabled = IsPluginEnabled();
                    UpdateTrayTooltip(_lastPluginEnabled, IsSmtcOnly());
                    if (_mc != null)
                    {
                        ApplySkinTheme();
                        if (_lastPluginEnabled)
                        {
                            QueryAndPushState(true);
                        }
                    }
                    if (!_syncTimer.Enabled)
                    {
                        _syncTimer.Start();
                        PluginLog.Write("SyncTimer started (interval=" + _syncTimer.Interval + "ms, mc=" + (_mc != null ? "ok" : "pending") + ")");
                    }
                }
            }
            catch (Exception ex)
            {
                PluginLog.Write("TryEnsureEngineAndSync() exception: " + ex);
            }
        }

        private bool IsPluginEnabled()
        {
            if (_engine == IntPtr.Zero) return true;
            try
            {
                return NativeMethods.jl_get_plugin_enabled(_engine) != 0;
            }
            catch
            {
                return true;
            }
        }

        private bool IsSmtcOnly()
        {
            if (_engine == IntPtr.Zero) return false;
            try
            {
                return NativeMethods.jl_get_smtc_only(_engine) != 0;
            }
            catch
            {
                return false;
            }
        }

        private void UpdateTrayTooltip(bool enabled, bool smtcOnly)
        {
            if (_trayIcon != null)
            {
                string nextText;
                if (!enabled)
                {
                    nextText = "JRiver 中文歌词 (已暂停)";
                }
                else if (smtcOnly)
                {
                    nextText = "JRiver 中文歌词 (仅 SMTC)";
                }
                else
                {
                    nextText = "JRiver 中文歌词 (AMLL)";
                }
                if (_trayIcon.Text != nextText) _trayIcon.Text = nextText;
            }
        }

        private void SyncPluginEnabledState()
        {
            bool cur = IsPluginEnabled();
            UpdateTrayTooltip(cur, IsSmtcOnly());
            if (_lastPluginEnabled != cur)
            {
                _lastPluginEnabled = cur;
                if (cur && _mc != null)
                {
                    QueryAndPushState(true);
                }
            }
        }

        private void OnSyncTimerTick(object sender, EventArgs e)
        {
            if (_shuttingDown || this.IsDisposed) return;
            if (_mc == null && !_triedRotFallback)
            {
                _triedRotFallback = true;
                try
                {
                    object rotMc = Marshal.GetActiveObject("MediaJukebox Application");
                    if (rotMc != null)
                    {
                        _mc = rotMc;
                        PluginLog.Write("ROT fallback attached to MediaJukebox Application: " + _mc.GetType().FullName);
                        ApplySkinTheme();
                        if (IsPluginEnabled())
                        {
                            QueryAndPushState(true);
                            return;
                        }
                    }
                }
                catch (Exception ex)
                {
                    PluginLog.Write("ROT fallback unavailable: " + ex.Message);
                }
            }
            SyncPluginEnabledState();
            if (!IsPluginEnabled())
            {
                if (_syncTimer != null && _syncTimer.Interval != 1500) _syncTimer.Interval = 1500;
                return;
            }
            QueryAndPushState(false);
        }

        private void ApplySkinTheme()
        {
            if (_mc == null || _engine == IntPtr.Zero) return;
            try
            {
                object bgObj = ComDispatch.Call(_mc, "GetSkinInfo", "List", "BackColor");
                object fgObj = ComDispatch.Call(_mc, "GetSkinInfo", "List", "TextColor");
                int bg = bgObj != null ? Convert.ToInt32(bgObj) : -1;
                int fg = fgObj != null ? Convert.ToInt32(fgObj) : -1;
                uint bgRgb = ColorRefToRgb(bg, 0x181A20u);
                uint fgRgb = ColorRefToRgb(fg, 0xECEFF4u);
                NativeMethods.jl_set_theme(_engine, bgRgb, fgRgb, 0x5CE1E6u);
            }
            catch
            {
            }
        }

        private static uint ColorRefToRgb(int colorRef, uint fallback)
        {
            if (colorRef < 0) return fallback;
            uint r = (uint)(colorRef & 0xFF);
            uint g = (uint)((colorRef >> 8) & 0xFF);
            uint b = (uint)((colorRef >> 16) & 0xFF);
            return (r << 16) | (g << 8) | b;
        }

        private static bool IsValidMcwsResponse(string res)
        {
            if (string.IsNullOrEmpty(res)) return false;
            return res.IndexOf("Status=\"OK\"", StringComparison.OrdinalIgnoreCase) >= 0
                && res.IndexOf("<Item", StringComparison.OrdinalIgnoreCase) >= 0;
        }

        private string CallWebService(string path)
        {
            if (_mc == null || string.IsNullOrEmpty(path)) return null;
            try
            {
                object resObj = ComDispatch.Call(_mc, "ProcessWebService", path, "");
                string res = resObj != null ? Convert.ToString(resObj) : null;
                if (!string.IsNullOrEmpty(res)) return res;
            }
            catch
            {
            }
            return null;
        }

        private Dictionary<string, string> GetPlaybackItems()
        {
            string xml = null;
            if (!string.IsNullOrEmpty(_workingMcwsPath))
            {
                string cand = CallWebService(_workingMcwsPath);
                if (IsValidMcwsResponse(cand))
                {
                    xml = cand;
                }
                else
                {
                    _workingMcwsPath = null;
                }
            }
            if (string.IsNullOrEmpty(xml))
            {
                string[] paths = new string[]
                {
                    "Playback/Info?Zone=-1",
                    "Playback/Info",
                    "MCWS/v1/Playback/Info?Zone=-1"
                };
                for (int i = 0; i < paths.Length; i++)
                {
                    string cand = CallWebService(paths[i]);
                    if (IsValidMcwsResponse(cand))
                    {
                        xml = cand;
                        _workingMcwsPath = paths[i];
                        PluginLog.Write("MCWS active path: " + _workingMcwsPath);
                        break;
                    }
                }
            }
            if (string.IsNullOrEmpty(xml)) return null;

            var dict = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            try
            {
                using (var sr = new StringReader(xml))
                using (var reader = XmlReader.Create(sr))
                {
                    string activeItemName = null;
                    StringBuilder itemValue = null;
                    while (reader.Read())
                    {
                        if (reader.NodeType == XmlNodeType.Element && string.Equals(reader.Name, "Item", StringComparison.OrdinalIgnoreCase))
                        {
                            string name = reader.GetAttribute("Name");
                            if (!string.IsNullOrEmpty(name))
                            {
                                if (reader.IsEmptyElement)
                                {
                                    dict[name] = string.Empty;
                                    activeItemName = null;
                                    itemValue = null;
                                }
                                else
                                {
                                    activeItemName = name;
                                    itemValue = new StringBuilder();
                                }
                            }
                        }
                        else if (activeItemName != null)
                        {
                            if (reader.NodeType == XmlNodeType.Text || reader.NodeType == XmlNodeType.CDATA || reader.NodeType == XmlNodeType.SignificantWhitespace)
                            {
                                itemValue.Append(reader.Value);
                            }
                            else if (reader.NodeType == XmlNodeType.EndElement && string.Equals(reader.Name, "Item", StringComparison.OrdinalIgnoreCase))
                            {
                                dict[activeItemName] = itemValue.ToString();
                                activeItemName = null;
                                itemValue = null;
                            }
                        }
                    }
                }
            }
            catch
            {
                return null;
            }
            return dict;
        }

        private static long NowMonotonicMs()
        {
            long freq = Stopwatch.Frequency;
            return freq > 0 ? (Stopwatch.GetTimestamp() * 1000L) / freq : (DateTime.UtcNow.Ticks / TimeSpan.TicksPerMillisecond);
        }

        private void QueryAndPushState(bool forceTrackUpdate)
        {
            if (_mc == null || _engine == IntPtr.Zero) return;
            try
            {
                long nowMs = NowMonotonicMs();
                object pb = GetActivePlayback();
                int comState = -1;
                int comPos = -1;
                if (pb != null)
                {
                    comState = ComDispatch.GetInt(pb, "State", 0);
                    comPos = ComDispatch.GetInt(pb, "Position", 0);
                    if (!forceTrackUpdate
                        && !string.IsNullOrEmpty(_lastTrackIdentity)
                        && comState == _lastComState
                        && comPos == _lastComPosSec
                        && (nowMs - _lastFullPollMs < 2000L))
                    {
                        if (_syncTimer != null)
                        {
                            int targetInterval = (comState == 2) ? 250 : 1500;
                            if (_syncTimer.Interval != targetInterval) _syncTimer.Interval = targetInterval;
                        }
                        return;
                    }
                    _lastComState = comState;
                    _lastComPosSec = comPos;
                }

                int state = 0;
                int fileKey = 0;
                long posMs = 0;
                long durMs = 0;
                int sampleRate = 0;
                int bitDepth = 0;
                int bitrate = 0;
                string fileType = string.Empty;
                string title = string.Empty;
                string artist = string.Empty;
                string album = string.Empty;

                bool canTryMcws = (_mcwsFailCount < 1) || (nowMs >= _nextMcwsRetryMs);
                Dictionary<string, string> items = canTryMcws ? GetPlaybackItems() : null;
                if (items != null && items.Count > 0)
                {
                    _mcwsFailCount = 0;
                    _lastFullPollMs = nowMs;
                    state = ParseInt(items, "State", 0);
                    fileKey = ParseInt(items, "FileKey", 0);
                    posMs = ParseLong(items, "PositionMS", 0);
                    durMs = ParseLong(items, "DurationMS", 0);
                    sampleRate = ParseInt(items, "SampleRate", 0);
                    bitDepth = ParseInt(items, "Bitdepth", 0);
                    bitrate = ParseInt(items, "Bitrate", 0);
                    title = GetDict(items, "Name");
                    artist = GetDict(items, "Artist");
                    album = GetDict(items, "Album");
                }
                else
                {
                    if (canTryMcws)
                    {
                        _mcwsFailCount++;
                        _nextMcwsRetryMs = nowMs + 60000L;
                        if (!_loggedComFallback)
                        {
                            _loggedComFallback = true;
                            PluginLog.Write("MCWS unavailable, switched to pure IDispatch COM fallback (pb=" + (pb != null ? "ok" : "null") + ")");
                        }
                    }
                    if (pb != null)
                    {
                        state = ComDispatch.GetInt(pb, "State", 0);
                        posMs = ComDispatch.GetLong(pb, "Position", 0) * 1000L;
                        durMs = ComDispatch.GetLong(pb, "Duration", 0) * 1000L;
                        sampleRate = ComDispatch.GetInt(pb, "Samplerate", 0);
                        bitDepth = ComDispatch.GetInt(pb, "Bitspersample", 0);
                        bitrate = ComDispatch.GetInt(pb, "Bitrate", 0);
                    }
                    if (forceTrackUpdate || _lastFileKey <= 0 || (nowMs - _lastFullPollMs >= 2000L))
                    {
                        _lastFullPollMs = nowMs;
                        object playing = GetActivePlayingFile();
                        if (playing != null)
                        {
                            object kObj = ComDispatch.Call(playing, "GetKey");
                            if (kObj != null)
                            {
                                try { fileKey = Convert.ToInt32(kObj); } catch { }
                            }
                            title = ComDispatch.GetStr(playing, "Name");
                            artist = ComDispatch.GetStr(playing, "Artist");
                            album = ComDispatch.GetStr(playing, "Album");
                        }
                    }
                    else
                    {
                        fileKey = _lastFileKey;
                    }
                }

                if (_syncTimer != null)
                {
                    int targetInterval = (state == 2) ? 250 : 1500;
                    if (_syncTimer.Interval != targetInterval) _syncTimer.Interval = targetInterval;
                }

                string identity = fileKey > 0
                    ? ("key:" + fileKey.ToString())
                    : (!string.IsNullOrEmpty(title) || !string.IsNullOrEmpty(artist) || !string.IsNullOrEmpty(album)
                        ? (title + "|" + artist + "|" + album)
                        : _lastTrackIdentity);

                bool trackChanged = forceTrackUpdate || fileKey != _lastFileKey || identity != _lastTrackIdentity;
                if (trackChanged)
                {
                    _lastFileKey = fileKey;
                    _lastTrackIdentity = identity;
                    _lastState = state;
                    _lastHostPosMs = posMs;
                    _lastDurMs = durMs;

                    string filePath = string.Empty;
                    string embeddedLyrics = string.Empty;
                    string albumArtist = string.Empty;
                    string coverPath = string.Empty;
                    string genre = string.Empty;
                    uint trackNumber = 0;
                    uint albumTrackCount = 0;

                    object fileObj = null;
                    try
                    {
                        if (fileKey > 0) fileObj = ComDispatch.Call(_mc, "GetFileByKey", fileKey);
                        if (fileObj == null) fileObj = GetActivePlayingFile();
                        if (fileObj != null)
                        {
                            filePath = ComDispatch.GetStr(fileObj, "Filename");
                            embeddedLyrics = ComDispatch.GetStr(fileObj, "Lyrics");
                            fileType = ComDispatch.GetStr(fileObj, "Filetype");
                            albumArtist = ComDispatch.GetStr(fileObj, "AlbumArtist");
                            genre = ComDispatch.GetStr(fileObj, "Genre");

                            object tnObj = ComDispatch.Call(fileObj, "Get", "Track #", true);
                            int tn = 0;
                            if (tnObj != null && int.TryParse(Convert.ToString(tnObj), out tn) && tn > 0)
                                trackNumber = (uint)tn;

                            object tcObj = ComDispatch.Call(fileObj, "Get", "Total Tracks", true);
                            int tc = 0;
                            if (tcObj != null && int.TryParse(Convert.ToString(tcObj), out tc) && tc > 0)
                                albumTrackCount = (uint)tc;

                            object imgObj = ComDispatch.Call(fileObj, "GetImageFile", 0);
                            if (imgObj != null) coverPath = Convert.ToString(imgObj) ?? string.Empty;

                            if (string.IsNullOrEmpty(title)) title = ComDispatch.GetStr(fileObj, "Name");
                            if (string.IsNullOrEmpty(artist)) artist = ComDispatch.GetStr(fileObj, "Artist");
                            if (string.IsNullOrEmpty(album)) album = ComDispatch.GetStr(fileObj, "Album");
                            if (durMs <= 0) durMs = ComDispatch.GetLong(fileObj, "Duration", 0) * 1000L;
                        }
                    }
                    catch
                    {
                    }

                    if (durMs > 0) _lastDurMs = durMs;
                    _currentCoverPath = coverPath;

                    if (!_loggedFirstTrack && (fileKey > 0 || !string.IsNullOrEmpty(title)))
                    {
                        _loggedFirstTrack = true;
                        PluginLog.Write(string.Format(
                            "First track synced: state={0}, fileKey={1}, title={2}, artist={3}, hasCover={4}",
                            state, fileKey, title, artist, !string.IsNullOrEmpty(coverPath)));
                    }

                    var payload = new Dictionary<string, object>
                    {
                        { "file_key", fileKey },
                        { "title", title },
                        { "artist", artist },
                        { "album", album },
                        { "album_artist", albumArtist },
                        { "file_path", filePath },
                        { "cover_path", coverPath },
                        { "embedded_lyrics", embeddedLyrics },
                        { "duration_ms", durMs },
                        { "position_ms", posMs },
                        { "state", state },
                        { "sample_rate", sampleRate },
                        { "bit_depth", bitDepth },
                        { "bitrate", bitrate },
                        { "file_type", fileType },
                        { "genre", genre },
                        { "track_number", trackNumber },
                        { "album_track_count", albumTrackCount }
                    };
                    byte[] utf8 = Encoding.UTF8.GetBytes(_json.Serialize(payload));
                    NativeMethods.jl_set_track(_engine, utf8, utf8.Length);
                }
                else
                {
                    if (durMs <= 0 && _lastDurMs <= 0)
                    {
                        try
                        {
                            object fileObj = (fileKey > 0) ? ComDispatch.Call(_mc, "GetFileByKey", fileKey) : null;
                            if (fileObj == null) fileObj = GetActivePlayingFile();
                            if (fileObj != null) durMs = ComDispatch.GetLong(fileObj, "Duration", 0) * 1000L;
                        }
                        catch
                        {
                        }
                    }
                    if (durMs > 0) _lastDurMs = durMs;
                    else if (_lastDurMs > 0) durMs = _lastDurMs;

                    if (_lastState == state && _lastHostPosMs == posMs) return;
                    bool isSeek = _lastHostPosMs >= 0 && Math.Abs(posMs - _lastHostPosMs) > 1800;
                    _lastState = state;
                    _lastHostPosMs = posMs;
                    NativeMethods.jl_sync_playback(_engine, state, posMs, durMs);
                    BroadcastClock(state, posMs, durMs, isSeek);
                }
            }
            catch (Exception ex)
            {
                PluginLog.Write("QueryAndPushState() exception: " + ex);
            }
        }

        private object GetActivePlayback()
        {
            try
            {
                object zones = ComDispatch.Call(_mc, "GetZones");
                if (zones != null)
                {
                    object idxObj = ComDispatch.Call(zones, "GetActiveZone");
                    int zoneIdx = idxObj != null ? Convert.ToInt32(idxObj) : -1;
                    if (zoneIdx >= 0)
                    {
                        object az = ComDispatch.Call(zones, "GetZone", zoneIdx);
                        if (az != null)
                        {
                            object pb = ComDispatch.Call(az, "GetPlayback");
                            if (pb != null) return pb;
                        }
                    }
                }
            }
            catch
            {
            }
            return ComDispatch.Call(_mc, "GetPlayback");
        }

        private object GetActivePlayingFile()
        {
            try
            {
                object zones = ComDispatch.Call(_mc, "GetZones");
                if (zones != null)
                {
                    object idxObj = ComDispatch.Call(zones, "GetActiveZone");
                    int zoneIdx = idxObj != null ? Convert.ToInt32(idxObj) : -1;
                    if (zoneIdx >= 0)
                    {
                        object az = ComDispatch.Call(zones, "GetZone", zoneIdx);
                        if (az != null)
                        {
                            object f = ComDispatch.Call(az, "GetPlayingFile");
                            if (f != null) return f;
                        }
                    }
                }
            }
            catch
            {
            }
            try
            {
                object pl = ComDispatch.Call(_mc, "GetCurPlaylist");
                if (pl != null)
                {
                    int pos = ComDispatch.GetInt(pl, "Position", -1);
                    if (pos >= 0) return ComDispatch.Call(pl, "GetFile", pos);
                }
            }
            catch
            {
            }
            return null;
        }

        protected override void WndProc(ref Message m)
        {
            if (m.Msg == WM_LYRICS_HOST_ACTION)
            {
                HandleHostAction(m.WParam.ToInt32(), m.LParam.ToInt64());
                return;
            }
            if (m.Msg == NativeMethods.WM_HOTKEY && _engine != IntPtr.Zero)
            {
                if (!IsPluginEnabled() || IsSmtcOnly()) return;
                int id = m.WParam.ToInt32();
                if (id == HOTKEY_TOGGLE_LOCK)
                {
                    int vis;
                    int locked;
                    NativeMethods.jl_get_desktop_state(_engine, out vis, out locked);
                    NativeMethods.jl_set_desktop_locked(_engine, locked == 0 ? 1 : 0);
                }
                else if (id == HOTKEY_TOGGLE_DESKTOP)
                {
                    NativeMethods.jl_toggle_desktop(_engine);
                }
                return;
            }
            base.WndProc(ref m);
        }

        private void HandleHostAction(int action, long arg)
        {
            try
            {
                switch (action)
                {
                    case HOST_ACTION_UI_DIRTY:
                        SyncPluginEnabledState();
                        BroadcastSnapshot();
                        return;
                    case HOST_ACTION_SEARCH_READY:
                        BroadcastSearchResults();
                        return;
                    case HOST_ACTION_OPEN_PANEL:
                        OpenStandalonePanel(false);
                        return;
                    case HOST_ACTION_OPEN_SEARCH:
                        OpenStandalonePanel(true);
                        return;
                }

                if (_mc == null) return;

                switch (action)
                {
                    case HOST_ACTION_SEEK_MS:
                        {
                            long ms = Math.Max(0, arg);
                            string r = (_mcwsFailCount < 1) ? CallWebService("Playback/Position?Zone=-1&Position=" + ms.ToString()) : null;
                            if (_mcwsFailCount < 1 && !IsValidMcwsResponse(r))
                                r = CallWebService("MCWS/v1/Playback/Position?Zone=-1&Position=" + ms.ToString());
                            if (!IsValidMcwsResponse(r))
                            {
                                object pb = GetActivePlayback();
                                if (pb != null) ComDispatch.SetProp(pb, "Position", (int)(ms / 1000L));
                            }
                            _lastComPosSec = -1;
                            _lastHostPosMs = ms;
                            BroadcastClock(_lastState < 0 ? 2 : _lastState, ms, 0, true);
                            QueryAndPushState(false);
                            break;
                        }
                    case HOST_ACTION_SAVE_TAG:
                        {
                            int fileKey;
                            IntPtr ptr = NativeMethods.jl_take_pending_tag_save(_engine, out fileKey);
                            while (ptr != IntPtr.Zero)
                            {
                                string lrcText = NativeMethods.TakeRustString(ptr);
                                if (fileKey > 0 && !string.IsNullOrEmpty(lrcText))
                                {
                                    object fileObj = ComDispatch.Call(_mc, "GetFileByKey", fileKey);
                                    if (fileObj != null)
                                    {
                                        ComDispatch.Call(fileObj, "Set", "Lyrics", lrcText);
                                        ComDispatch.Call(fileObj, "SaveToTag");
                                    }
                                }
                                ptr = NativeMethods.jl_take_pending_tag_save(_engine, out fileKey);
                            }
                            break;
                        }
                    case HOST_ACTION_PLAY_PAUSE:
                        {
                            object pb = GetActivePlayback();
                            if (pb != null)
                            {
                                int st = ComDispatch.GetInt(pb, "State", 0);
                                if (st == 2) ComDispatch.Call(pb, "Pause");
                                else ComDispatch.Call(pb, "Play");
                                _lastComState = -1;
                                QueryAndPushState(false);
                            }
                            break;
                        }
                    case HOST_ACTION_PLAY:
                        {
                            object pb = GetActivePlayback();
                            if (pb != null)
                            {
                                ComDispatch.Call(pb, "Play");
                                _lastComState = -1;
                                QueryAndPushState(false);
                            }
                            break;
                        }
                    case HOST_ACTION_PAUSE:
                        {
                            object pb = GetActivePlayback();
                            if (pb != null)
                            {
                                ComDispatch.Call(pb, "Pause");
                                _lastComState = -1;
                                QueryAndPushState(false);
                            }
                            break;
                        }
                    case HOST_ACTION_STOP:
                        {
                            object pb = GetActivePlayback();
                            if (pb != null)
                            {
                                ComDispatch.Call(pb, "Stop");
                                _lastComState = -1;
                                QueryAndPushState(false);
                            }
                            break;
                        }
                    case HOST_ACTION_PREV:
                        {
                            object pb = GetActivePlayback();
                            if (pb != null) ComDispatch.Call(pb, "Previous");
                            break;
                        }
                    case HOST_ACTION_NEXT:
                        {
                            object pb = GetActivePlayback();
                            if (pb != null) ComDispatch.Call(pb, "Next");
                            break;
                        }
                    case HOST_ACTION_SYNC_NOW:
                        _lastComPosSec = -1;
                        QueryAndPushState(false);
                        break;
                }
            }
            catch (Exception ex)
            {
                PluginLog.Write("HandleHostAction(" + action + ") exception: " + ex);
            }
        }

        private static string GetDict(Dictionary<string, string> dict, string key)
        {
            string val;
            return dict.TryGetValue(key, out val) ? (val ?? string.Empty) : string.Empty;
        }

        private static int ParseInt(Dictionary<string, string> dict, string key, int def)
        {
            string val;
            int n;
            return (dict.TryGetValue(key, out val) && int.TryParse(val, out n)) ? n : def;
        }

        private static long ParseLong(Dictionary<string, string> dict, string key, long def)
        {
            string val;
            long n;
            return (dict.TryGetValue(key, out val) && long.TryParse(val, out n)) ? n : def;
        }

        private void ShutdownPlugin(string reason)
        {
            if (_shuttingDown) return;
            _shuttingDown = true;
            PluginLog.Write("ShutdownPlugin(" + reason + ") start");
            try
            {
                if (_syncTimer != null)
                {
                    _syncTimer.Stop();
                    _syncTimer.Dispose();
                    _syncTimer = null;
                }
                if (_trayIcon != null)
                {
                    _trayIcon.Visible = false;
                }
                if (_hotkeysRegistered && this.IsHandleCreated)
                {
                    try
                    {
                        NativeMethods.UnregisterHotKey(this.Handle, HOTKEY_TOGGLE_LOCK);
                        NativeMethods.UnregisterHotKey(this.Handle, HOTKEY_TOGGLE_DESKTOP);
                    }
                    catch
                    {
                    }
                    _hotkeysRegistered = false;
                }
                if (_popupForm != null)
                {
                    try
                    {
                        _popupForm.AllowRealClose = true;
                        if (!_popupForm.IsDisposed)
                        {
                            _popupForm.Hide();
                            _popupForm.Close();
                            _popupForm.Dispose();
                        }
                    }
                    catch
                    {
                    }
                    _popupForm = null;
                }
                if (_embeddedHost != null)
                {
                    try { _embeddedHost.Dispose(); } catch { }
                    _embeddedHost = null;
                }
                _hosts.Clear();
                if (_engine != IntPtr.Zero)
                {
                    try { NativeMethods.jl_destroy(_engine); } catch { }
                    _engine = IntPtr.Zero;
                }
                if (_trayIcon != null)
                {
                    try { _trayIcon.Dispose(); } catch { }
                    _trayIcon = null;
                }
                if (_trayMenu != null)
                {
                    try { _trayMenu.Dispose(); } catch { }
                    _trayMenu = null;
                }
                if (_trayIconHandle != IntPtr.Zero)
                {
                    try { NativeMethods.DestroyIcon(_trayIconHandle); } catch { }
                    _trayIconHandle = IntPtr.Zero;
                }
                if (_mc != null)
                {
                    try
                    {
                        if (Marshal.IsComObject(_mc))
                        {
                            Marshal.FinalReleaseComObject(_mc);
                        }
                    }
                    catch
                    {
                    }
                    _mc = null;
                }
                PluginLog.Write("ShutdownPlugin(" + reason + ") complete");
            }
            catch (Exception ex)
            {
                PluginLog.Write("ShutdownPlugin(" + reason + ") exception: " + ex);
            }
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing)
            {
                ShutdownPlugin("Dispose");
            }
            base.Dispose(disposing);
        }
    }
}