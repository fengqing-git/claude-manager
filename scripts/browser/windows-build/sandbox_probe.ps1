# Read-only token/window queries for processes whose creation time and executable are known.
$ErrorActionPreference = 'Stop'
if (-not ('CmBrowser.SandboxProbe' -as [type])) {
    Add-Type -ReferencedAssemblies 'System.Drawing.dll', 'System.Core.dll' -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading.Tasks;

namespace CmBrowser {
    public sealed class TokenObservation {
        public int ProcessId;
        public string CreationUtc;
        public uint IntegrityRid;
        public bool IsLowIntegrity;
        public bool IsRestricted;
        public bool IsAppContainer;
    }
    public sealed class WindowObservation {
        public long Handle;
        public string Title;
        public int Width;
        public int Height;
    }
    public static class SandboxProbe {
        [StructLayout(LayoutKind.Sequential)]
        private struct FileTime { public uint Low; public uint High;
            public long Value { get { return ((long)High << 32) | Low; } } }
        [StructLayout(LayoutKind.Sequential)]
        private struct Rect { public int Left; public int Top; public int Right; public int Bottom; }
        private delegate bool EnumCallback(IntPtr window, IntPtr parameter);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern IntPtr OpenProcess(uint access, bool inherit, int processId);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool GetProcessTimes(IntPtr process, out FileTime creation,
            out FileTime exit, out FileTime kernel, out FileTime user);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool GetExitCodeProcess(IntPtr process, out uint code);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool QueryFullProcessImageName(IntPtr process, uint flags,
            StringBuilder name, ref uint length);
        [DllImport("kernel32.dll")]
        private static extern bool CloseHandle(IntPtr handle);
        [DllImport("advapi32.dll", SetLastError = true)]
        private static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
        [DllImport("advapi32.dll", SetLastError = true)]
        private static extern bool GetTokenInformation(IntPtr token, int informationClass,
            IntPtr information, uint length, out uint returned);
        [DllImport("advapi32.dll")]
        private static extern bool IsTokenRestricted(IntPtr token);
        [DllImport("advapi32.dll")]
        private static extern bool IsValidSid(IntPtr sid);
        [DllImport("advapi32.dll")]
        private static extern IntPtr GetSidSubAuthorityCount(IntPtr sid);
        [DllImport("advapi32.dll")]
        private static extern IntPtr GetSidSubAuthority(IntPtr sid, uint index);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool EnumWindows(EnumCallback callback, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
        [DllImport("user32.dll")]
        private static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool IsIconic(IntPtr window);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool GetWindowRect(IntPtr window, out Rect rect);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetWindowText(IntPtr window, StringBuilder title, int length);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool PrintWindow(IntPtr window, IntPtr context, uint flags);

        private static Win32Exception Failed(string operation) {
            return new Win32Exception(Marshal.GetLastWin32Error(), operation);
        }
        private static IntPtr UsePhysicalWindowCoordinates() {
            // PrintWindow renders physical pixels; GetWindowRect must use the same units.
            IntPtr previous = SetThreadDpiAwarenessContext(new IntPtr(-4));
            if (previous == IntPtr.Zero) throw Failed("SetThreadDpiAwarenessContext(PER_MONITOR_AWARE_V2)");
            return previous;
        }
        private static void RestoreWindowCoordinates(IntPtr previous) {
            if (previous != IntPtr.Zero && SetThreadDpiAwarenessContext(previous) == IntPtr.Zero)
                throw Failed("SetThreadDpiAwarenessContext(restore)");
        }
        private static void AssertAlive(IntPtr process) {
            uint code;
            if (!GetExitCodeProcess(process, out code)) throw Failed("GetExitCodeProcess");
            if (code != 259) throw new InvalidOperationException("The observed process has exited.");
        }
        private static IntPtr OpenExpected(int processId, long expectedCreation, string executable) {
            IntPtr process = OpenProcess(0x1000, false, processId);
            if (process == IntPtr.Zero) throw Failed("OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)");
            try {
                FileTime created, ended, kernel, user;
                if (!GetProcessTimes(process, out created, out ended, out kernel, out user)) throw Failed("GetProcessTimes");
                // CIM CreationDate has microsecond precision; native FILETIME has 100 ns precision.
                if (created.Value < expectedCreation || created.Value - expectedCreation >= 10)
                    throw new InvalidOperationException("The PID creation time changed.");
                StringBuilder image = new StringBuilder(32768);
                uint length = (uint)image.Capacity;
                if (!QueryFullProcessImageName(process, 0, image, ref length)) throw Failed("QueryFullProcessImageName");
                if (!String.Equals(Path.GetFullPath(image.ToString()), Path.GetFullPath(executable), StringComparison.OrdinalIgnoreCase))
                    throw new InvalidOperationException("The PID executable changed.");
                AssertAlive(process);
                return process;
            } catch { CloseHandle(process); throw; }
        }
        private static IntPtr TokenData(IntPtr token, int informationClass) {
            uint needed;
            bool first = GetTokenInformation(token, informationClass, IntPtr.Zero, 0, out needed);
            if ((!first && Marshal.GetLastWin32Error() != 122) || needed == 0 || needed > 65536)
                throw Failed("GetTokenInformation(size)");
            IntPtr data = Marshal.AllocHGlobal((int)needed);
            if (!GetTokenInformation(token, informationClass, data, needed, out needed)) {
                Win32Exception failure = Failed("GetTokenInformation(data)");
                Marshal.FreeHGlobal(data);
                throw failure;
            }
            return data;
        }
        public static TokenObservation Inspect(int processId, long creation, string executable) {
            IntPtr process = OpenExpected(processId, creation, executable);
            IntPtr token = IntPtr.Zero;
            try {
                if (!OpenProcessToken(process, 0x0008, out token)) throw Failed("OpenProcessToken(TOKEN_QUERY)");
                TokenObservation result = new TokenObservation();
                result.ProcessId = processId;
                FileTime created, ended, kernel, user;
                if (!GetProcessTimes(process, out created, out ended, out kernel, out user)) throw Failed("GetProcessTimes");
                result.CreationUtc = DateTime.FromFileTimeUtc(created.Value).ToString("o");
                IntPtr label = TokenData(token, 25);
                try {
                    IntPtr sid = Marshal.ReadIntPtr(label);
                    if (!IsValidSid(sid)) throw new InvalidOperationException("The integrity SID is invalid.");
                    IntPtr countAddress = GetSidSubAuthorityCount(sid);
                    if (countAddress == IntPtr.Zero) throw new InvalidOperationException("The integrity SID has no authority count.");
                    byte count = Marshal.ReadByte(countAddress);
                    if (count == 0 || count > 15) throw new InvalidOperationException("The integrity SID has no authority.");
                    IntPtr authority = GetSidSubAuthority(sid, (uint)(count - 1));
                    if (authority == IntPtr.Zero) throw new InvalidOperationException("The integrity authority is absent.");
                    result.IntegrityRid = unchecked((uint)Marshal.ReadInt32(authority));
                    result.IsLowIntegrity = result.IntegrityRid < 0x2000;
                } finally { Marshal.FreeHGlobal(label); }
                IntPtr appContainer = TokenData(token, 29);
                try { result.IsAppContainer = Marshal.ReadInt32(appContainer) != 0; }
                finally { Marshal.FreeHGlobal(appContainer); }
                result.IsRestricted = IsTokenRestricted(token);
                AssertAlive(process);
                return result;
            } finally { if (token != IntPtr.Zero) CloseHandle(token); CloseHandle(process); }
        }
        private static void AssertWindow(IntPtr window, int processId) {
            uint owner;
            if (GetWindowThreadProcessId(window, out owner) == 0 || owner != (uint)processId)
                throw new InvalidOperationException("The window no longer belongs to the test process.");
        }
        public static WindowObservation FindWindow(int processId, long creation, string executable) {
            IntPtr process = OpenExpected(processId, creation, executable);
            IntPtr previousDpi = IntPtr.Zero;
            try {
                previousDpi = UsePhysicalWindowCoordinates();
                WindowObservation best = null;
                EnumCallback callback = delegate(IntPtr window, IntPtr parameter) {
                    uint owner;
                    GetWindowThreadProcessId(window, out owner);
                    Rect bounds;
                    if (owner == (uint)processId && IsWindowVisible(window) && !IsIconic(window) && GetWindowRect(window, out bounds)) {
                        int width = bounds.Right - bounds.Left, height = bounds.Bottom - bounds.Top;
                        if (width > 200 && height > 100 && (best == null || (long)width * height > (long)best.Width * best.Height)) {
                            StringBuilder title = new StringBuilder(2048);
                            GetWindowText(window, title, title.Capacity);
                            best = new WindowObservation { Handle = window.ToInt64(), Title = title.ToString(), Width = width, Height = height };
                        }
                    }
                    return true;
                };
                if (!EnumWindows(callback, IntPtr.Zero)) throw Failed("EnumWindows");
                if (best == null) throw new InvalidOperationException("No visible test browser window was found.");
                AssertWindow(new IntPtr(best.Handle), processId);
                AssertAlive(process);
                return best;
            } finally {
                try { RestoreWindowCoordinates(previousDpi); }
                finally { CloseHandle(process); }
            }
        }
        public static void SaveWindow(long handle, int processId, long creation, string executable, string output) {
            Task capture = Task.Run(delegate { CaptureWindow(handle, processId, creation, executable, output); });
            if (!capture.Wait(15000)) throw new TimeoutException("PrintWindow did not complete; no desktop fallback is allowed.");
        }
        private static void CaptureWindow(long handle, int processId, long creation, string executable, string output) {
            IntPtr process = OpenExpected(processId, creation, executable);
            IntPtr previousDpi = IntPtr.Zero;
            try {
                previousDpi = UsePhysicalWindowCoordinates();
                IntPtr window = new IntPtr(handle);
                AssertWindow(window, processId);
                Rect bounds;
                if (IsIconic(window) || !GetWindowRect(window, out bounds)) throw new InvalidOperationException("The test window cannot be captured.");
                int width = bounds.Right - bounds.Left, height = bounds.Bottom - bounds.Top;
                if (width <= 0 || height <= 0 || (long)width * height > 50000000)
                    throw new InvalidOperationException("The test window dimensions are invalid.");
                using (Bitmap bitmap = new Bitmap(width, height, PixelFormat.Format32bppArgb)) {
                    using (Graphics graphics = Graphics.FromImage(bitmap)) {
                        IntPtr context = graphics.GetHdc();
                        try { if (!PrintWindow(window, context, 2)) throw Failed("PrintWindow"); }
                        finally { graphics.ReleaseHdc(context); }
                    }
                    AssertWindow(window, processId);
                    AssertAlive(process);
                    Rect after;
                    if (IsIconic(window) || !GetWindowRect(window, out after) ||
                        after.Right - after.Left != width || after.Bottom - after.Top != height)
                        throw new InvalidOperationException("The test window dimensions changed during capture.");
                    bool nonBlack = false;
                    for (int y = 0; y < height; y += Math.Max(1, height / 30))
                        for (int x = 0; x < width; x += Math.Max(1, width / 30)) {
                            Color color = bitmap.GetPixel(x, y);
                            nonBlack |= color.R != 0 || color.G != 0 || color.B != 0;
                        }
                    if (!nonBlack) throw new InvalidOperationException("PrintWindow returned black pixels; no desktop fallback is allowed.");
                    double scale = Math.Min(1.0, 1000.0 / Math.Max(width, height));
                    using (Bitmap scaled = new Bitmap(bitmap, new Size(Math.Max(1, (int)(width * scale)), Math.Max(1, (int)(height * scale)))))
                    using (FileStream file = new FileStream(output, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                        scaled.Save(file, ImageFormat.Jpeg);
                }
            } finally {
                try { RestoreWindowCoordinates(previousDpi); }
                finally { CloseHandle(process); }
            }
        }
    }
}
'@
}

function Get-CmSandboxEvidence([object[]]$RendererProcesses, [string]$Executable) {
    if ($null -eq $RendererProcesses -or $RendererProcesses.Count -eq 0) {
        return @{ renderer_count = 0; renderers = @(); passed = $false }
    }
    $rows = @($RendererProcesses | ForEach-Object {
        $renderer = $_
        try {
            $observed = [CmBrowser.SandboxProbe]::Inspect([int]$renderer.ProcessId,
                $renderer.CreationDate.ToUniversalTime().ToFileTimeUtc(), $Executable)
            @{ pid = $observed.ProcessId; creation_utc = $observed.CreationUtc;
                integrity_rid = $observed.IntegrityRid; low_integrity = $observed.IsLowIntegrity;
                restricted_token = $observed.IsRestricted; is_app_container = $observed.IsAppContainer;
                passed = ($observed.IsLowIntegrity -or $observed.IsRestricted); error = $null }
        } catch {
            @{ pid = $renderer.ProcessId; passed = $false; error = $_.Exception.GetBaseException().Message }
        }
    })
    return @{ renderer_count = $rows.Count; renderers = $rows;
        passed = ($rows.Count -gt 0 -and @($rows | Where-Object { -not $_.passed }).Count -eq 0) }
}
