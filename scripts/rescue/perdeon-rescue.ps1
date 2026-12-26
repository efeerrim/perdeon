#Requires -Version 5.1
<#
.SYNOPSIS
    Independent display rescue tool for the Perdeon test kit (Windows 10 1607+ and Windows 11).

.DESCRIPTION
    Saves, compares and restores the native Windows display layout with OS mechanisms only
    (CCD: QueryDisplayConfig / SetDisplayConfig, with DisplaySwitch.exe as the last resort).
    It never calls the perdeon binary, needs no administrator rights, no modules and no network.

      snapshot   save the current layout
      restore    put the saved layout back exactly
      verify     compare the current layout with the saved one
      watch      wait for the test harness; clean up if it dies or runs out of time
      emergency  no snapshot needed: stop a leftover test daemon, force an extended desktop
      selftest   non-mutating self check (used by CI)

    Exit codes: 0 ok, 1 failure, 2 usage, 3 no native mechanism in this session, 4 layout differs.

    ENCODING: this file must stay UTF-8 WITH BOM. Windows PowerShell 5.1 reads BOM-less scripts
    as ANSI and would garble the Turkish messages. selftest checks this.

    COMPATIBILITY: Windows PowerShell 5.1 syntax, and C# 5 inside $NativeSource because 5.1
    compiles it with the .NET Framework compiler. The emergency path must also keep working in
    Constrained Language Mode, so everything it calls before the CCD branch is cmdlet-only.

.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File perdeon-rescue.ps1 -Action emergency
#>
# Plain strings on purpose: validating by hand yields exit code 2 instead of a binder error (1).
param(
    [string]$Action = '',
    [string]$Dir = '',
    [string]$ParentPid = '',
    [string]$TimeoutSec = ''
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

$ExtraArguments = @($args)
$FullLanguage = ("$($ExecutionContext.SessionState.LanguageMode)" -eq 'FullLanguage')

$ExitOk = 0
$ExitFailure = 1
$ExitUsage = 2
$ExitUnsupported = 3
$ExitDiffers = 4

$ErrorAccessDenied = 5
$ErrorInvalidParameter = 87
$PollMs = 500
$SettleMs = 3000
$DaemonGraceSec = 3

$OutStream = $null
$ErrStream = $null
$LogFile = ''
$Silent = $false

# --------------------------------------------------------------------------------------------
# Native layer. No pointers or C 'long' fields are involved, so the layout is identical on
# x86, x64 and arm64; selftest asserts the sizes and offsets on the machine it runs on.
# --------------------------------------------------------------------------------------------
$NativeSource = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

namespace PerdeonRescue
{
    // DISPLAYCONFIG_PATH_INFO (72 bytes), flattened. LUIDs are read as one 64-bit value.
    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    public struct PathInfo
    {
        public long SourceAdapter;
        public uint SourceId;
        public uint SourceModeInfo;
        public uint SourceStatus;
        public long TargetAdapter;
        public uint TargetId;
        public uint TargetModeInfo;
        public uint OutputTechnology;
        public uint Rotation;
        public uint Scaling;
        public uint RefreshNumerator;
        public uint RefreshDenominator;
        public uint ScanLineOrdering;
        public int TargetAvailable;
        public uint TargetStatus;
        public uint Flags;
    }

    // DISPLAYCONFIG_MODE_INFO (64 bytes). Raw0..Raw5 cover the whole union so that a managed
    // copy never loses bytes; the named fields overlay the source and target variants.
    [StructLayout(LayoutKind.Explicit, Size = 64)]
    public struct ModeInfo
    {
        [FieldOffset(0)] public uint InfoType;
        [FieldOffset(4)] public uint Id;
        [FieldOffset(8)] public long Adapter;
        [FieldOffset(16)] public ulong Raw0;
        [FieldOffset(24)] public ulong Raw1;
        [FieldOffset(32)] public ulong Raw2;
        [FieldOffset(40)] public ulong Raw3;
        [FieldOffset(48)] public ulong Raw4;
        [FieldOffset(56)] public ulong Raw5;
        [FieldOffset(16)] public uint SourceWidth;
        [FieldOffset(20)] public uint SourceHeight;
        [FieldOffset(28)] public int SourceX;
        [FieldOffset(32)] public int SourceY;
        [FieldOffset(32)] public uint VSyncNumerator;
        [FieldOffset(36)] public uint VSyncDenominator;
    }

    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    public struct DeviceInfoHeader
    {
        public uint Type;
        public uint Size;
        public long Adapter;
        public uint Id;
    }

    [StructLayout(LayoutKind.Sequential, Pack = 4, CharSet = CharSet.Unicode)]
    public struct SourceDeviceName
    {
        public DeviceInfoHeader Header;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string GdiDeviceName;
    }

    [StructLayout(LayoutKind.Sequential, Pack = 4, CharSet = CharSet.Unicode)]
    public struct AdapterName
    {
        public DeviceInfoHeader Header;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string DevicePath;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct Point
    {
        public int X;
        public int Y;
    }

    public sealed class DisplayState
    {
        public PathInfo[] Paths = new PathInfo[0];
        public ModeInfo[] Modes = new ModeInfo[0];
        public bool VirtualModeAware;
        public uint TopologyId;
        public int Error;
    }

    public sealed class DisplayEntry
    {
        public string Id = "";
        public string Gdi = "";
        public int X;
        public int Y;
        public uint Width;
        public uint Height;
        public uint RefreshNumerator;
        public uint RefreshDenominator;
        public uint Rotation;
        public uint Scaling;
        public uint Dpi;
    }

    public static class Ccd
    {
        public const uint QdcAllPaths = 0x1;
        public const uint QdcOnlyActivePaths = 0x2;
        public const uint QdcDatabaseCurrent = 0x4;
        public const uint QdcVirtualModeAware = 0x10;

        public const uint SdcTopologyExtend = 0x4;
        public const uint SdcUseDatabaseCurrent = 0xF;
        public const uint SdcUseSuppliedDisplayConfig = 0x20;
        public const uint SdcValidate = 0x40;
        public const uint SdcApply = 0x80;
        public const uint SdcAllowChanges = 0x400;
        public const uint SdcVirtualModeAware = 0x8000;

        public const uint ModeTypeSource = 1;
        public const uint ModeTypeTarget = 2;
        public const uint ModeTypeDesktopImage = 3;

        private const uint PathActive = 0x1;
        private const uint PathSupportVirtualMode = 0x8;
        private const uint DeviceInfoGetSourceName = 1;
        private const uint DeviceInfoGetAdapterName = 4;
        private const int ErrorInsufficientBuffer = 122;

        [DllImport("user32.dll")]
        private static extern int GetDisplayConfigBufferSizes(uint flags, out uint pathCount, out uint modeCount);

        [DllImport("user32.dll")]
        private static extern int QueryDisplayConfig(uint flags, ref uint pathCount, [In, Out] PathInfo[] paths,
            ref uint modeCount, [In, Out] ModeInfo[] modes, IntPtr topologyId);

        [DllImport("user32.dll")]
        private static extern int SetDisplayConfig(uint pathCount, [In] PathInfo[] paths, uint modeCount,
            [In] ModeInfo[] modes, uint flags);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int DisplayConfigGetDeviceInfo(ref SourceDeviceName request);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int DisplayConfigGetDeviceInfo(ref AdapterName request);

        public static DisplayState Query(uint flags)
        {
            DisplayState state = new DisplayState();
            state.VirtualModeAware = (flags & QdcVirtualModeAware) != 0;
            // The topology id may only be requested together with QDC_DATABASE_CURRENT.
            IntPtr topology = IntPtr.Zero;
            if ((flags & QdcDatabaseCurrent) != 0)
            {
                topology = Marshal.AllocHGlobal(4);
                Marshal.WriteInt32(topology, 0);
            }
            try
            {
                // A hotplug between the two calls makes the buffers too small; ask again.
                for (int attempt = 0; attempt < 5; attempt++)
                {
                    uint pathCount;
                    uint modeCount;
                    state.Error = GetDisplayConfigBufferSizes(flags, out pathCount, out modeCount);
                    if (state.Error != 0) { return state; }
                    PathInfo[] paths = new PathInfo[pathCount];
                    ModeInfo[] modes = new ModeInfo[modeCount];
                    state.Error = QueryDisplayConfig(flags, ref pathCount, paths, ref modeCount, modes, topology);
                    if (state.Error == ErrorInsufficientBuffer) { continue; }
                    if (state.Error != 0) { return state; }
                    Array.Resize(ref paths, (int)pathCount);
                    Array.Resize(ref modes, (int)modeCount);
                    state.Paths = paths;
                    state.Modes = modes;
                    if (topology != IntPtr.Zero) { state.TopologyId = (uint)Marshal.ReadInt32(topology); }
                    return state;
                }
                return state;
            }
            finally
            {
                if (topology != IntPtr.Zero) { Marshal.FreeHGlobal(topology); }
            }
        }

        public static int Supply(DisplayState state, uint flags)
        {
            flags |= SdcUseSuppliedDisplayConfig;
            if (state.VirtualModeAware) { flags |= SdcVirtualModeAware; }
            return SetDisplayConfig((uint)state.Paths.Length, state.Paths, (uint)state.Modes.Length, state.Modes, flags);
        }

        public static int ApplyTopology(uint topologyFlags)
        {
            return SetDisplayConfig(0, null, 0, null, topologyFlags | SdcApply);
        }

        public static string GetAdapterPath(long adapter)
        {
            AdapterName request = new AdapterName();
            request.Header.Type = DeviceInfoGetAdapterName;
            request.Header.Size = (uint)Marshal.SizeOf(typeof(AdapterName));
            request.Header.Adapter = adapter;
            return DisplayConfigGetDeviceInfo(ref request) == 0 && request.DevicePath != null ? request.DevicePath : "";
        }

        public static string GetSourceName(long adapter, uint sourceId)
        {
            SourceDeviceName request = new SourceDeviceName();
            request.Header.Type = DeviceInfoGetSourceName;
            request.Header.Size = (uint)Marshal.SizeOf(typeof(SourceDeviceName));
            request.Header.Adapter = adapter;
            request.Header.Id = sourceId;
            return DisplayConfigGetDeviceInfo(ref request) == 0 && request.GdiDeviceName != null ? request.GdiDeviceName : "";
        }

        public static long[] GetAdapters(DisplayState state)
        {
            List<long> adapters = new List<long>();
            foreach (PathInfo path in state.Paths)
            {
                if (!adapters.Contains(path.SourceAdapter)) { adapters.Add(path.SourceAdapter); }
                if (!adapters.Contains(path.TargetAdapter)) { adapters.Add(path.TargetAdapter); }
            }
            return adapters.ToArray();
        }

        // Targets with a monitor attached, as "adapter:target". Needs a QDC_ALL_PATHS state.
        public static string[] GetAvailableTargets(DisplayState state)
        {
            List<string> targets = new List<string>();
            foreach (PathInfo path in state.Paths)
            {
                string key = TargetKey(path.TargetAdapter, path.TargetId);
                if (path.TargetAvailable != 0 && !targets.Contains(key)) { targets.Add(key); }
            }
            return targets.ToArray();
        }

        public static string TargetKey(long adapter, uint targetId)
        {
            return adapter.ToString() + ":" + targetId.ToString();
        }

        // A plain index is a full 32-bit value; in a packed one the high half is the source/target
        // index and the low half the clone group / desktop image index.
        public static int GetSourceModeIndex(PathInfo path) { return DecodeIndex(path.SourceModeInfo, path.Flags, true); }
        public static int GetTargetModeIndex(PathInfo path) { return DecodeIndex(path.TargetModeInfo, path.Flags, true); }
        public static int GetDesktopModeIndex(PathInfo path)
        {
            return IsPacked(path.TargetModeInfo, path.Flags) ? DecodeIndex(path.TargetModeInfo, path.Flags, false) : -1;
        }

        // The documentation ties packing to the path flag alone. Drivers without virtual mode
        // support (Hyper-V, basic display) contradict it: asked with QDC_VIRTUAL_MODE_AWARE they
        // leave the flag out and pack anyway, with an invalid (0xFFFF) low half. No plain index
        // gets that large, so the value itself tells the two apart.
        private static bool IsPacked(uint value, uint flags)
        {
            return (flags & PathSupportVirtualMode) != 0 || value >= 0xFFFF;
        }

        private static int DecodeIndex(uint value, uint flags, bool high)
        {
            if (!IsPacked(value, flags)) { return (int)value; }
            uint half = high ? value >> 16 : value & 0xFFFF;
            return half == 0xFFFF ? -1 : (int)half;
        }

        public static DisplayEntry[] Describe(DisplayState state)
        {
            List<DisplayEntry> entries = new List<DisplayEntry>();
            foreach (PathInfo path in state.Paths)
            {
                if ((path.Flags & PathActive) == 0) { continue; }
                DisplayEntry entry = new DisplayEntry();
                entry.Id = GetAdapterPath(path.TargetAdapter) + "|" + path.TargetId.ToString();
                entry.Gdi = GetSourceName(path.SourceAdapter, path.SourceId);
                entry.Rotation = path.Rotation;
                entry.Scaling = path.Scaling;
                entry.RefreshNumerator = path.RefreshNumerator;
                entry.RefreshDenominator = path.RefreshDenominator;
                int source = GetSourceModeIndex(path);
                if (HasMode(state, source, ModeTypeSource))
                {
                    entry.X = state.Modes[source].SourceX;
                    entry.Y = state.Modes[source].SourceY;
                    entry.Width = state.Modes[source].SourceWidth;
                    entry.Height = state.Modes[source].SourceHeight;
                    entry.Dpi = Desktop.GetDpi(entry.X + (int)(entry.Width / 2), entry.Y + (int)(entry.Height / 2));
                }
                int target = GetTargetModeIndex(path);
                if (HasMode(state, target, ModeTypeTarget))
                {
                    entry.RefreshNumerator = state.Modes[target].VSyncNumerator;
                    entry.RefreshDenominator = state.Modes[target].VSyncDenominator;
                }
                entries.Add(entry);
            }
            entries.Sort(delegate(DisplayEntry a, DisplayEntry b) { return string.CompareOrdinal(a.Id, b.Id); });
            return entries.ToArray();
        }

        private static bool HasMode(DisplayState state, int index, uint type)
        {
            return index >= 0 && index < state.Modes.Length && state.Modes[index].InfoType == type;
        }

        // Rebuilds a saved state for the current boot: adapter LUIDs change across reboots, and
        // monitors that are gone must be left out or Windows rejects the whole configuration.
        // A null 'available' means "unknown", in which case nothing is left out.
        public static DisplayState Retarget(DisplayState saved, long[] oldAdapters, long[] newAdapters, string[] available)
        {
            Dictionary<long, long> adapters = new Dictionary<long, long>();
            for (int i = 0; i < oldAdapters.Length; i++) { adapters[oldAdapters[i]] = newAdapters[i]; }

            List<PathInfo> paths = new List<PathInfo>();
            List<ModeInfo> modes = new List<ModeInfo>();
            Dictionary<int, int> modeMap = new Dictionary<int, int>();
            foreach (PathInfo original in saved.Paths)
            {
                PathInfo path = original;
                if (!adapters.ContainsKey(path.SourceAdapter) || !adapters.ContainsKey(path.TargetAdapter)) { continue; }
                path.SourceAdapter = adapters[path.SourceAdapter];
                path.TargetAdapter = adapters[path.TargetAdapter];
                if (available != null && Array.IndexOf(available, TargetKey(path.TargetAdapter, path.TargetId)) < 0) { continue; }

                int source = KeepMode(saved, GetSourceModeIndex(original), adapters, modes, modeMap);
                int target = KeepMode(saved, GetTargetModeIndex(original), adapters, modes, modeMap);
                path.SourceModeInfo = source < 0 ? 0xFFFFFFFF : (uint)source;
                path.TargetModeInfo = target < 0 ? 0xFFFFFFFF : (uint)target;
                if (IsPacked(original.SourceModeInfo, path.Flags))
                {
                    path.SourceModeInfo = (HalfIndex(source) << 16) | (original.SourceModeInfo & 0xFFFF);
                }
                if (IsPacked(original.TargetModeInfo, path.Flags))
                {
                    int desktop = KeepMode(saved, GetDesktopModeIndex(original), adapters, modes, modeMap);
                    path.TargetModeInfo = (HalfIndex(target) << 16) | HalfIndex(desktop);
                }
                paths.Add(path);
            }

            DisplayState result = new DisplayState();
            result.VirtualModeAware = saved.VirtualModeAware;
            result.Paths = paths.ToArray();
            result.Modes = modes.ToArray();
            return result;
        }

        private static uint HalfIndex(int index) { return index < 0 ? 0xFFFFu : (uint)index; }

        private static int KeepMode(DisplayState saved, int index, Dictionary<long, long> adapters,
            List<ModeInfo> modes, Dictionary<int, int> modeMap)
        {
            if (index < 0 || index >= saved.Modes.Length) { return -1; }
            if (modeMap.ContainsKey(index)) { return modeMap[index]; }
            ModeInfo mode = saved.Modes[index];
            if (adapters.ContainsKey(mode.Adapter)) { mode.Adapter = adapters[mode.Adapter]; }
            modes.Add(mode);
            modeMap[index] = modes.Count - 1;
            return modes.Count - 1;
        }

        public static string EncodePaths(PathInfo[] items) { return Encode(items, items.Length, typeof(PathInfo)); }
        public static string EncodeModes(ModeInfo[] items) { return Encode(items, items.Length, typeof(ModeInfo)); }

        public static PathInfo[] DecodePaths(string text, int count)
        {
            PathInfo[] items = new PathInfo[count];
            Decode(text, items, count, typeof(PathInfo));
            return items;
        }

        public static ModeInfo[] DecodeModes(string text, int count)
        {
            ModeInfo[] items = new ModeInfo[count];
            Decode(text, items, count, typeof(ModeInfo));
            return items;
        }

        private static string Encode(object items, int count, Type type)
        {
            byte[] bytes = new byte[count * Marshal.SizeOf(type)];
            GCHandle handle = GCHandle.Alloc(items, GCHandleType.Pinned);
            try { Marshal.Copy(handle.AddrOfPinnedObject(), bytes, 0, bytes.Length); }
            finally { handle.Free(); }
            return Convert.ToBase64String(bytes);
        }

        private static void Decode(string text, object items, int count, Type type)
        {
            byte[] bytes = Convert.FromBase64String(text);
            if (bytes.Length != count * Marshal.SizeOf(type)) { throw new FormatException("snapshot blob has an unexpected size"); }
            GCHandle handle = GCHandle.Alloc(items, GCHandleType.Pinned);
            try { Marshal.Copy(bytes, 0, handle.AddrOfPinnedObject(), bytes.Length); }
            finally { handle.Free(); }
        }

        // Returns "" when every size and offset matches the Windows SDK, otherwise the mismatch.
        public static string CheckLayout()
        {
            string result = "";
            result += Expect("PathInfo", Marshal.SizeOf(typeof(PathInfo)), 72);
            result += Expect("PathInfo.TargetAdapter", OffsetOf(typeof(PathInfo), "TargetAdapter"), 20);
            result += Expect("PathInfo.Rotation", OffsetOf(typeof(PathInfo), "Rotation"), 40);
            result += Expect("PathInfo.TargetAvailable", OffsetOf(typeof(PathInfo), "TargetAvailable"), 60);
            result += Expect("PathInfo.Flags", OffsetOf(typeof(PathInfo), "Flags"), 68);
            result += Expect("ModeInfo", Marshal.SizeOf(typeof(ModeInfo)), 64);
            result += Expect("ModeInfo.SourceX", OffsetOf(typeof(ModeInfo), "SourceX"), 28);
            result += Expect("ModeInfo.VSyncNumerator", OffsetOf(typeof(ModeInfo), "VSyncNumerator"), 32);
            result += Expect("SourceDeviceName", Marshal.SizeOf(typeof(SourceDeviceName)), 84);
            result += Expect("AdapterName", Marshal.SizeOf(typeof(AdapterName)), 276);
            return result;
        }

        private static int OffsetOf(Type type, string field) { return Marshal.OffsetOf(type, field).ToInt32(); }

        private static string Expect(string name, int actual, int expected)
        {
            return actual == expected ? "" : name + "=" + actual.ToString() + " (expected " + expected.ToString() + ") ";
        }
    }

    public static class Desktop
    {
        private const uint MonitorDefaultToNull = 0;
        private const int JobObjectExtendedLimitInformation = 9;
        private const int JobLimitFlagsOffset = 16;
        private const int JobLimitKillOnJobClose = 0x2000;

        [DllImport("user32.dll")] private static extern bool ClipCursor(IntPtr rect);
        [DllImport("user32.dll")] private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
        [DllImport("user32.dll")] private static extern IntPtr MonitorFromPoint(Point point, uint flags);
        [DllImport("shcore.dll")] private static extern int GetDpiForMonitor(IntPtr monitor, int type, out uint dpiX, out uint dpiY);
        [DllImport("kernel32.dll")] private static extern uint GetConsoleProcessList(uint[] ids, uint count);
        [DllImport("kernel32.dll")] private static extern bool FreeConsole();
        [DllImport("kernel32.dll")]
        private static extern bool QueryInformationJobObject(IntPtr job, int infoClass, IntPtr info, uint size, IntPtr returned);

        // Pointer confinement is a system-wide ClipCursor rectangle; anyone may lift it.
        public static bool ReleasePointer()
        {
            try { return ClipCursor(IntPtr.Zero); }
            catch (Exception) { return false; }
        }

        // Effective DPI of the monitor at a physical desktop position, 0 when unknown. The thread
        // is made per-monitor aware for the call; otherwise Windows reports the system DPI.
        public static uint GetDpi(int x, int y)
        {
            try
            {
                IntPtr previous = SetThreadDpiAwarenessContext(new IntPtr(-4));
                if (previous == IntPtr.Zero) { previous = SetThreadDpiAwarenessContext(new IntPtr(-3)); }
                try
                {
                    Point point = new Point();
                    point.X = x;
                    point.Y = y;
                    IntPtr monitor = MonitorFromPoint(point, MonitorDefaultToNull);
                    uint dpiX;
                    uint dpiY;
                    if (monitor == IntPtr.Zero || GetDpiForMonitor(monitor, 0, out dpiX, out dpiY) != 0) { return 0; }
                    return dpiX;
                }
                finally
                {
                    if (previous != IntPtr.Zero) { SetThreadDpiAwarenessContext(previous); }
                }
            }
            catch (Exception) { return 0; }
        }

        // Closing a console window or pressing Ctrl+C in it reaches every attached process. If
        // this console is shared with anyone else (the harness), leave it.
        public static bool LeaveSharedConsole()
        {
            try
            {
                uint[] ids = new uint[16];
                return GetConsoleProcessList(ids, (uint)ids.Length) > 1 && FreeConsole();
            }
            catch (Exception) { return false; }
        }

        // True when the surrounding job object would kill this process together with its parent.
        public static bool DiesWithJob()
        {
            int size = IntPtr.Size == 8 ? 144 : 112;
            IntPtr info = Marshal.AllocHGlobal(size);
            try
            {
                return QueryInformationJobObject(IntPtr.Zero, JobObjectExtendedLimitInformation, info, (uint)size, IntPtr.Zero)
                    && (Marshal.ReadInt32(info, JobLimitFlagsOffset) & JobLimitKillOnJobClose) != 0;
            }
            catch (Exception) { return false; }
            finally { Marshal.FreeHGlobal(info); }
        }
    }
}
'@

# --------------------------------------------------------------------------------------------
# Output and small helpers
# --------------------------------------------------------------------------------------------

# When redirected, write UTF-8 bytes directly: 5.1 would use the OEM code page, and changing
# [Console]::OutputEncoding would also change the user's console window.
function Initialize-Output {
    if (-not $FullLanguage) { return }
    try {
        if ([Console]::IsOutputRedirected) { $script:OutStream = [Console]::OpenStandardOutput() }
        if ([Console]::IsErrorRedirected) { $script:ErrStream = [Console]::OpenStandardError() }
    } catch {
        $script:OutStream = $null
        $script:ErrStream = $null
    }
}

function Write-Message([string]$Text, [string]$Kind = 'info') {
    if ($script:LogFile) {
        $stamp = Get-Date -Format 'yyyy-MM-dd HH:mm:ss'
        try { [System.IO.File]::AppendAllText($script:LogFile, "$stamp $Text`r`n") } catch { $null = $_ }
    }
    if ($script:Silent) { return }

    $stream = $script:OutStream
    if ($Kind -eq 'error') { $stream = $script:ErrStream }
    if ($stream) {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($Text + [Environment]::NewLine)
        $stream.Write($bytes, 0, $bytes.Length)
        $stream.Flush()
        return
    }
    if ($Kind -eq 'error') { Write-Host $Text -ForegroundColor Red }
    elseif ($Kind -eq 'warn') { Write-Host $Text -ForegroundColor Yellow }
    elseif ($Kind -eq 'ok') { Write-Host $Text -ForegroundColor Green }
    else { Write-Host $Text }
}

function Get-ErrorText($ErrorRecord) {
    $text = "$($ErrorRecord.Exception.Message)"
    if ($FullLanguage -and $ErrorRecord.Exception.InnerException) { $text = $ErrorRecord.Exception.InnerException.Message }
    return $text
}

function Get-UtcStamp {
    return [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ', [Globalization.CultureInfo]::InvariantCulture)
}

# Written to a sibling file first, so a reader or a crash never sees half a file.
function Write-StateFile([string]$Path, [string[]]$Lines) {
    $partial = "$Path.tmp"
    [System.IO.File]::WriteAllText($partial, (($Lines -join "`n") + "`n"))
    Move-Item -LiteralPath $partial -Destination $Path -Force
}

function Read-StateFile([string]$Path) {
    $map = @{}
    foreach ($line in @(Get-Content -LiteralPath $Path -Encoding UTF8)) {
        $at = $line.IndexOf('=')
        if ($at -gt 0) { $map[$line.Substring(0, $at).Trim()] = $line.Substring($at + 1).Trim() }
    }
    return $map
}

function Show-Usage([string]$Problem) {
    Write-Message $Problem 'error'
    Write-Message 'Kullanım: perdeon-rescue.ps1 -Action <snapshot|restore|verify|watch|emergency|selftest> [-Dir KLASÖR] [-ParentPid PID] [-TimeoutSec SANİYE]' 'error'
    exit $ExitUsage
}

# --------------------------------------------------------------------------------------------
# Run directories
# --------------------------------------------------------------------------------------------

function Get-RunRoot { return Join-Path $env:LOCALAPPDATA 'PerdeonTest' }

function Get-RunDirectories([string]$Marker) {
    $root = Get-RunRoot
    if (-not (Test-Path -LiteralPath $root)) { return }
    Get-ChildItem -LiteralPath $root -Directory |
        ForEach-Object { Join-Path $_.FullName $Marker } |
        Where-Object { Test-Path -LiteralPath $_ } |
        ForEach-Object { Get-Item -LiteralPath $_ } |
        Sort-Object -Property LastWriteTimeUtc -Descending |
        ForEach-Object { $_.DirectoryName }
}

function Resolve-RunDirectory {
    # A quoted path ending in a backslash reaches us with a stray quote.
    $given = $Dir.Trim().TrimEnd('"')
    if ($given) { return $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($given) }
    if ($Action -eq 'snapshot') {
        return Join-Path (Get-RunRoot) ([DateTime]::Now.ToString('yyyyMMdd-HHmmss', [Globalization.CultureInfo]::InvariantCulture))
    }
    $newest = @(Get-RunDirectories 'snapshot.meta')
    if ($newest.Count -eq 0) {
        Write-Message "Kayıtlı ekran düzeni bulunamadı ($(Get-RunRoot)). Görüntüyü geri getirmek için acil kurtarmayı çalıştırın: -Action emergency" 'error'
        exit $ExitFailure
    }
    return $newest[0]
}

# --------------------------------------------------------------------------------------------
# Leftover test daemon (cmdlet-only: also used in Constrained Language Mode)
# --------------------------------------------------------------------------------------------

function Get-TestDaemon([string]$RunDir) {
    $file = Join-Path $RunDir 'daemon.pid'
    if (-not (Test-Path -LiteralPath $file)) { return $null }
    if ("$(Get-Content -LiteralPath $file -TotalCount 1)" -notmatch '(\d{1,9})\s*$') { return $null }
    $process = Get-Process -Id ([int]$Matches[1]) -ErrorAction SilentlyContinue
    # PIDs are recycled: only a perdeon.exe that already existed when the file was written counts.
    if (-not $process -or $process.ProcessName -ne 'perdeon') { return $null }
    $started = $null
    try { $started = $process.StartTime } catch { $null = $_ }
    if ($started -and $started -gt (Get-Item -LiteralPath $file).LastWriteTime.AddSeconds(5)) { return $null }
    return $process
}

function Stop-TestDaemon([string]$RunDir) {
    $process = Get-TestDaemon $RunDir
    if (-not $process) { return 'not-running' }
    $id = $process.Id
    $taskkill = Join-Path (Join-Path $env:SystemRoot 'System32') 'taskkill.exe'
    if (Test-Path -LiteralPath $taskkill) {
        # Native stderr must not become a terminating error under 5.1.
        $ErrorActionPreference = 'SilentlyContinue'
        & $taskkill /PID $id 2>&1 | Out-Null
        $ErrorActionPreference = 'Stop'
        Wait-Process -Id $id -Timeout $DaemonGraceSec -ErrorAction SilentlyContinue
    }
    if (-not (Get-Process -Id $id -ErrorAction SilentlyContinue)) {
        Write-Message "Test süreci kapatıldı (PID $id)."
        return 'stopped'
    }
    Stop-Process -Id $id -Force -ErrorAction SilentlyContinue
    Wait-Process -Id $id -Timeout 5 -ErrorAction SilentlyContinue
    if (Get-Process -Id $id -ErrorAction SilentlyContinue) {
        Write-Message "Test süreci kapatılamadı (PID $id)." 'error'
        return 'failed'
    }
    Write-Message "Test süreci zorla kapatıldı (PID $id)."
    return 'killed'
}

# --------------------------------------------------------------------------------------------
# DisplaySwitch.exe (cmdlet-only as well)
# --------------------------------------------------------------------------------------------

function Get-WindowsBuild {
    try {
        $key = Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
        return [int]$key.CurrentBuildNumber
    } catch { return 0 }
}

function Invoke-DisplaySwitch([string]$Argument) {
    # A 32-bit PowerShell sees SysWOW64 as System32, which has no DisplaySwitch.exe.
    foreach ($folder in 'Sysnative', 'System32') {
        $tool = Join-Path (Join-Path $env:SystemRoot $folder) 'DisplaySwitch.exe'
        if (-not (Test-Path -LiteralPath $tool)) { continue }
        try {
            $process = Start-Process -FilePath $tool -ArgumentList $Argument -PassThru
            Wait-Process -Id $process.Id -Timeout 5 -ErrorAction SilentlyContinue
            return $true
        } catch {
            Write-Message "DisplaySwitch.exe çalıştırılamadı: $(Get-ErrorText $_)" 'warn'
        }
    }
    return $false
}

# Windows 11 22H2 replaced the /extend style switches with numbers in a servicing update; the
# form it does not understand merely opens the projection panel.
function Get-ExtendArguments {
    if ((Get-WindowsBuild) -ge 22621) { return '3', '/extend' }
    return , '/extend'
}

# --------------------------------------------------------------------------------------------
# Layout model: the summary file and the live layout go through the same reader
# --------------------------------------------------------------------------------------------

function ConvertTo-LayoutLines($Entries) {
    $entries = @($Entries)
    $lines = @("display.count=$($entries.Count)")
    for ($i = 0; $i -lt $entries.Count; $i++) {
        $entry = $entries[$i]
        $prefix = "display.$($i + 1)"
        $rotation = "$($entry.Rotation)"
        if ($entry.Rotation -ge 1 -and $entry.Rotation -le 4) { $rotation = "$(90 * ($entry.Rotation - 1))" }
        $mirrors = @()
        for ($j = 0; $j -lt $entries.Count; $j++) {
            # Extended displays never overlap, so a shared origin means mirroring. This also
            # covers mirrors across two graphics adapters, which have different source ids.
            if ($j -ne $i -and $entries[$j].X -eq $entry.X -and $entries[$j].Y -eq $entry.Y) { $mirrors += ($j + 1) }
        }
        $lines += "$prefix.id=$($entry.Id)"
        $lines += "$prefix.name=$("$($entry.Gdi)".Replace('\\.\', ''))"
        $lines += "$prefix.position=$($entry.X),$($entry.Y)"
        $lines += "$prefix.size=$($entry.Width)x$($entry.Height)"
        $lines += "$prefix.refresh=$($entry.RefreshNumerator)/$($entry.RefreshDenominator)"
        $lines += "$prefix.rotation=$rotation"
        $lines += "$prefix.scaling=$($entry.Scaling)"
        $lines += "$prefix.dpi=$($entry.Dpi)"
        $lines += "$prefix.primary=$([int]($entry.X -eq 0 -and $entry.Y -eq 0))"
        $lines += "$prefix.mirrors=$($mirrors -join ',')"
    }
    return $lines
}

function ConvertFrom-LayoutMap($Map) {
    for ($i = 1; $i -le [int]$Map['display.count']; $i++) {
        $prefix = "display.$i"
        $mirrorIds = @("$($Map["$prefix.mirrors"])".Split(',') | Where-Object { $_ } | ForEach-Object { $Map["display.$_.id"] })
        $refresh = "$($Map["$prefix.refresh"])".Split('/')
        $hertz = 0.0
        if ([double]$refresh[1] -gt 0) { $hertz = [double]$refresh[0] / [double]$refresh[1] }
        [pscustomobject]@{
            Number   = $i
            Id       = $Map["$prefix.id"]
            Name     = $Map["$prefix.name"]
            Position = $Map["$prefix.position"]
            Size     = $Map["$prefix.size"]
            Hertz    = $hertz
            Rotation = $Map["$prefix.rotation"]
            Scaling  = $Map["$prefix.scaling"]
            Dpi      = [int]$Map["$prefix.dpi"]
            Primary  = $Map["$prefix.primary"]
            Mirrors  = $mirrorIds.Count
            MirrorOf = ($mirrorIds -join ';')
        }
    }
}

function ConvertTo-Map([string[]]$Lines) {
    $map = @{}
    foreach ($line in $Lines) {
        $at = $line.IndexOf('=')
        $map[$line.Substring(0, $at)] = $line.Substring($at + 1)
    }
    return $map
}

function Format-Hertz([double]$Value) {
    return $Value.ToString('0.##', [Globalization.CultureInfo]::InvariantCulture)
}

function Format-Display($Display) {
    $text = "Ekran $($Display.Number) ($($Display.Name)): $($Display.Size), $(Format-Hertz $Display.Hertz) Hz, konum $($Display.Position)"
    if ($Display.Rotation -ne '0') { $text += ", dönüş $($Display.Rotation) derece" }
    if ($Display.Dpi -gt 0) { $text += ", ölçek %$([int]($Display.Dpi * 100 / 96))" }
    if ($Display.Primary -eq '1') { $text += ', ana ekran' }
    if ($Display.Mirrors -gt 0) { $text += ', yansıtılıyor' }
    return $text
}

function New-Difference([string]$Label, [string]$Field, [string]$Saved, [string]$Now) {
    return [pscustomobject]@{ Label = $Label; Field = $Field; Saved = $Saved; Now = $Now }
}

function Compare-Layout($Saved, $Current) {
    $savedIds = @($Saved | ForEach-Object { $_.Id })
    foreach ($want in $Saved) {
        $label = "Ekran $($want.Number) ($($want.Name))"
        $have = $Current | Where-Object { $_.Id -eq $want.Id } | Select-Object -First 1
        if (-not $have) { New-Difference $label 'durum' 'açık' 'kapalı'; continue }
        if ($have.Position -ne $want.Position) { New-Difference $label 'konum' $want.Position $have.Position }
        if ($have.Size -ne $want.Size) { New-Difference $label 'çözünürlük' $want.Size $have.Size }
        # 59.94 and 60 Hz are different modes; rational rounding by the driver is not.
        if ([Math]::Abs($have.Hertz - $want.Hertz) -gt 0.02) {
            New-Difference $label 'yenileme' "$(Format-Hertz $want.Hertz) Hz" "$(Format-Hertz $have.Hertz) Hz"
        }
        if ($have.Rotation -ne $want.Rotation) { New-Difference $label 'dönüş' $want.Rotation $have.Rotation }
        if ($have.Scaling -ne $want.Scaling) { New-Difference $label 'sığdırma' $want.Scaling $have.Scaling }
        if ($have.Primary -ne $want.Primary) { New-Difference $label 'ana ekran' $want.Primary $have.Primary }
        if ($have.MirrorOf -ne $want.MirrorOf) { New-Difference $label 'yansıtma' "$($want.Mirrors) ekranla" "$($have.Mirrors) ekranla" }
        if ($have.Dpi -gt 0 -and $want.Dpi -gt 0 -and $have.Dpi -ne $want.Dpi) {
            New-Difference $label 'ölçek' "%$([int]($want.Dpi * 100 / 96))" "%$([int]($have.Dpi * 100 / 96))"
        }
    }
    foreach ($have in $Current) {
        if ($savedIds -notcontains $have.Id) { New-Difference "Yeni ekran ($($have.Name))" 'durum' 'kapalı' 'açık' }
    }
}

function Write-Differences($Differences) {
    foreach ($item in $Differences) {
        Write-Message "  FARK $($item.Label): $($item.Field) kayıtta $($item.Saved), şimdi $($item.Now)" 'warn'
    }
}

function Get-TopologyName([int]$Id) {
    $names = @{ 1 = 'yalnız bilgisayar ekranı'; 2 = 'çoğalt'; 4 = 'genişlet'; 8 = 'yalnız ikinci ekran' }
    if ($names.ContainsKey($Id)) { return $names[$Id] }
    return 'bilinmiyor'
}

# --------------------------------------------------------------------------------------------
# Live state
# --------------------------------------------------------------------------------------------

function Get-NativeState([bool]$VirtualModeAware) {
    $flags = [PerdeonRescue.Ccd]::QdcOnlyActivePaths
    if ($VirtualModeAware) { $flags = $flags -bor [PerdeonRescue.Ccd]::QdcVirtualModeAware }
    return [PerdeonRescue.Ccd]::Query($flags)
}

# The topology Windows itself remembers for these monitors (Win+P); 0 when it cannot be read.
function Get-SavedTopologyId {
    $state = [PerdeonRescue.Ccd]::Query([PerdeonRescue.Ccd]::QdcDatabaseCurrent)
    if ($state.Error -ne 0) { return 0 }
    return [int]$state.TopologyId
}

# The layout lines of the first state that is complete. Two unreadable layouts would compare equal
# and pass for "restored", so a display without a resolution is an error here, never a value.
function Get-LayoutLines($States) {
    foreach ($state in $States) {
        $problem = "Windows hata kodu $($state.Error)"
        if ($state.Error -ne 0) { continue }
        $problem = 'bir ekranın çözünürlüğü okunamadı'
        $entries = @([PerdeonRescue.Ccd]::Describe($state))
        if (@($entries | Where-Object { $_.Width -eq 0 -or $_.Height -eq 0 }).Count -eq 0) { return ConvertTo-LayoutLines $entries }
    }
    throw "QueryDisplayConfig: $problem"
}

function Get-CurrentLayout {
    return @(ConvertFrom-LayoutMap (ConvertTo-Map (Get-LayoutLines @((Get-NativeState $true), (Get-NativeState $false)))))
}

function Stop-Unsupported([string]$Reason) {
    Write-Message $Reason 'error'
    exit $ExitUnsupported
}

# Loads the native layer and proves that this session can read the display configuration.
function Initialize-Native {
    if (-not $FullLanguage) {
        Stop-Unsupported 'Bu bilgisayarda PowerShell kısıtlı modda çalışıyor (kurum güvenlik ilkesi). Ekran düzeni kaydedilemez veya karşılaştırılamaz; bu testi burada çalıştırmayın. Acil kurtarma (-Action emergency) yine de çalışır.'
    }
    try {
        Add-Type -TypeDefinition $NativeSource -IgnoreWarnings
        $state = Get-NativeState $false
    } catch {
        Stop-Unsupported "Windows ekran arabirimi yüklenemedi: $(Get-ErrorText $_)"
    }
    if ($state.Error -eq $ErrorAccessDenied) {
        Stop-Unsupported 'Windows bu oturumda ekran düzenine erişim vermiyor. Uzak Masaüstü ile bağlıysanız ya da ekran kilitliyse, bilgisayarın başında ve oturum açıkken yeniden deneyin.'
    }
    if ($state.Error -ne 0) { Stop-Unsupported "Windows ekran düzeni okunamadı (hata kodu $($state.Error))." }
    if ($state.Paths.Length -eq 0) { Stop-Unsupported 'Bu oturumda etkin ekran yok.' }
}

# --------------------------------------------------------------------------------------------
# Snapshot
# --------------------------------------------------------------------------------------------

function Save-NativeState([string]$Path, $State) {
    Write-StateFile $Path @(
        "virtual_mode_aware=$([int]$State.VirtualModeAware)"
        'path_size=72'
        'mode_size=64'
        "path_count=$($State.Paths.Length)"
        "mode_count=$($State.Modes.Length)"
        "paths=$([PerdeonRescue.Ccd]::EncodePaths($State.Paths))"
        "modes=$([PerdeonRescue.Ccd]::EncodeModes($State.Modes))"
    )
}

function Read-NativeState([string]$Path) {
    $map = Read-StateFile $Path
    $state = New-Object PerdeonRescue.DisplayState
    $state.VirtualModeAware = ($map['virtual_mode_aware'] -eq '1')
    $state.Paths = [PerdeonRescue.Ccd]::DecodePaths($map['paths'], [int]$map['path_count'])
    $state.Modes = [PerdeonRescue.Ccd]::DecodeModes($map['modes'], [int]$map['mode_count'])
    return $state
}

function Read-Snapshot([string]$RunDir) {
    $metaFile = Join-Path $RunDir 'snapshot.meta'
    if (-not (Test-Path -LiteralPath $metaFile)) { throw "Bu klasörde ekran kaydı yok: $RunDir" }
    $meta = Read-StateFile $metaFile
    if ($meta['format'] -ne '1' -or $meta['backend'] -ne 'windows-ccd') {
        throw "Ekran kaydı bu araçla oluşturulmamış veya bozuk: $RunDir"
    }
    $adapterMap = Read-StateFile (Join-Path $RunDir 'snapshot.native.adapters')
    $adapters = for ($i = 1; $i -le [int]$adapterMap['adapter.count']; $i++) {
        [pscustomobject]@{ Luid = [long]$adapterMap["adapter.$i.luid"]; Path = $adapterMap["adapter.$i.path"] }
    }
    # Preferred form first. The legacy form is a second, independent way in should a driver
    # reject the virtual-mode one.
    $states = foreach ($name in 'snapshot.native.virtual', 'snapshot.native.legacy') {
        $file = Join-Path $RunDir $name
        if (Test-Path -LiteralPath $file) { Read-NativeState $file }
    }
    return [pscustomobject]@{
        TopologyId = [int]$meta['db_topology']
        Layout     = @(ConvertFrom-LayoutMap (Read-StateFile (Join-Path $RunDir 'snapshot.native.layout')))
        Adapters   = @($adapters)
        States     = @($states)
    }
}

function New-Snapshot([string]$RunDir) {
    if (Test-Path -LiteralPath (Join-Path $RunDir 'snapshot.meta')) {
        throw "Bu klasörde zaten bir ekran kaydı var; üzerine yazılmadı: $RunDir"
    }
    $null = New-Item -ItemType Directory -Path $RunDir -Force

    $legacy = Get-NativeState $false
    if ($legacy.Error -ne 0) { throw "QueryDisplayConfig: Windows hata kodu $($legacy.Error)" }
    $best = $legacy
    $virtual = Get-NativeState $true
    $layout = Get-LayoutLines @($virtual, $legacy)
    if ($virtual.Error -eq 0) {
        Save-NativeState (Join-Path $RunDir 'snapshot.native.virtual') $virtual
        $best = $virtual
    }
    Save-NativeState (Join-Path $RunDir 'snapshot.native.legacy') $legacy

    $adapters = @([PerdeonRescue.Ccd]::GetAdapters($best))
    $lines = @("adapter.count=$($adapters.Count)")
    for ($i = 0; $i -lt $adapters.Count; $i++) {
        $lines += "adapter.$($i + 1).luid=$($adapters[$i])"
        $lines += "adapter.$($i + 1).path=$([PerdeonRescue.Ccd]::GetAdapterPath($adapters[$i]))"
    }
    Write-StateFile (Join-Path $RunDir 'snapshot.native.adapters') $lines
    Write-StateFile (Join-Path $RunDir 'snapshot.native.layout') $layout

    # Written last: a directory without snapshot.meta is not a snapshot.
    Write-StateFile (Join-Path $RunDir 'snapshot.meta') @(
        'format=1'
        'platform=windows'
        'backend=windows-ccd'
        "created_utc=$(Get-UtcStamp)"
        "windows_build=$(Get-WindowsBuild)"
        "pointer_size=$([IntPtr]::Size)"
        "db_topology=$(Get-SavedTopologyId)"
    )
}

# --------------------------------------------------------------------------------------------
# Restore
# --------------------------------------------------------------------------------------------

# Current adapters and attached targets. Inactive paths matter here: the test may have switched
# off the only output of an adapter.
function Get-Hardware {
    $state = [PerdeonRescue.Ccd]::Query([PerdeonRescue.Ccd]::QdcAllPaths)
    $targets = $null
    if ($state.Error -eq 0) { $targets = [PerdeonRescue.Ccd]::GetAvailableTargets($state) }
    else { $state = Get-NativeState $false }
    $adapters = foreach ($luid in [PerdeonRescue.Ccd]::GetAdapters($state)) {
        [pscustomobject]@{ Luid = $luid; Path = [PerdeonRescue.Ccd]::GetAdapterPath($luid) }
    }
    return [pscustomobject]@{ Adapters = @($adapters); Targets = $targets }
}

function ConvertTo-CurrentState($Saved, $SavedAdapters, $Hardware) {
    $old = @()
    $new = @()
    foreach ($adapter in $SavedAdapters) {
        $match = $Hardware.Adapters |
            Where-Object { ($adapter.Path -and $_.Path -eq $adapter.Path) -or (-not $adapter.Path -and $_.Luid -eq $adapter.Luid) } |
            Select-Object -First 1
        if ($match) {
            $old += $adapter.Luid
            $new += $match.Luid
        }
    }
    return [PerdeonRescue.Ccd]::Retarget($Saved, [long[]]$old, [long[]]$new, $Hardware.Targets)
}

# Mode changes settle asynchronously; report the last difference seen when time is up.
function Wait-SavedLayout($Snapshot, [int]$TimeoutMs = $SettleMs) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        try { $differences = @(Compare-Layout $Snapshot.Layout (Get-CurrentLayout)) }
        catch { $differences = @(New-Difference 'Windows' 'sorgu' 'okunabilir' (Get-ErrorText $_)) }
        if ($differences.Count -eq 0 -or $watch.ElapsedMilliseconds -ge $TimeoutMs) { return $differences }
        Start-Sleep -Milliseconds 250
    }
}

# Windows cannot set the per-monitor DPI scale through CCD, so it never justifies a mode change.
function Test-NeedsModeChange($Differences) {
    return @($Differences | Where-Object { $_.Field -ne 'ölçek' }).Count -gt 0
}

# Same displays on, same mirroring: good enough to stop trying ever blunter fallbacks. No method
# can bring back a monitor that is no longer attached, so those are not held against the result.
function Test-Acceptable($Differences, [int]$Detached) {
    $switched = @($Differences | Where-Object { $_.Field -eq 'durum' })
    $serious = @($Differences | Where-Object {
            $_.Field -eq 'sorgu' -or ($_.Field -eq 'yansıtma' -and ($Detached -eq 0 -or $_.Now -ne '0 ekranla')) })
    return $switched.Count -le $Detached -and $serious.Count -eq 0
}

function Invoke-Supply($State) {
    if ($State.Paths.Length -eq 0) {
        Write-Message 'Kayıttaki ekranların hiçbiri şu anda bağlı değil.' 'warn'
        return $ErrorInvalidParameter
    }
    # Ask for the exact configuration first; let Windows adjust it only when it must. Never
    # SDC_SAVE_TO_DATABASE: the user's own saved layout is not ours to overwrite.
    $flags = [uint32]0
    $code = [PerdeonRescue.Ccd]::Supply($State, [PerdeonRescue.Ccd]::SdcValidate)
    if ($code -ne 0) {
        $flags = [PerdeonRescue.Ccd]::SdcAllowChanges
        $code = [PerdeonRescue.Ccd]::Supply($State, $flags -bor [PerdeonRescue.Ccd]::SdcValidate)
    }
    if ($code -eq 0) { $code = [PerdeonRescue.Ccd]::Supply($State, $flags -bor [PerdeonRescue.Ccd]::SdcApply) }
    return $code
}

function New-RestoreResult([string]$Outcome, [string]$Method, $Differences, [int]$Code) {
    return [pscustomobject]@{ Outcome = $Outcome; Method = $Method; Differences = @($Differences); Code = $Code }
}

function Invoke-Restore($Snapshot) {
    $null = [PerdeonRescue.Desktop]::ReleasePointer()
    $differences = @(Wait-SavedLayout $Snapshot 0)
    $code = 0

    # Selecting a topology (Win+P, or an application doing the same) changes which one Windows
    # returns to after a reboot or replug. Re-select the original one before the exact layout.
    $topology = Get-SavedTopologyId
    $topologyChanged = ($Snapshot.TopologyId -ne 0 -and $topology -ne 0 -and $topology -ne $Snapshot.TopologyId)
    if ($topologyChanged) {
        $code = [PerdeonRescue.Ccd]::ApplyTopology([uint32]$Snapshot.TopologyId)
        Write-Message "Windows'un hatırladığı görünüm geri alınıyor: $(Get-TopologyName $topology) -> $(Get-TopologyName $Snapshot.TopologyId) (kod $code)"
        $differences = @(Wait-SavedLayout $Snapshot 1000)
    }
    if (-not (Test-NeedsModeChange $differences)) {
        $outcome = 'already-ok'
        $method = 'none'
        if ($topologyChanged) {
            $outcome = 'restored'
            $method = 'topology'
        }
        if ($differences.Count -gt 0) { $outcome = 'partial' }
        return New-RestoreResult $outcome $method $differences $code
    }

    $hardware = Get-Hardware
    $detached = 0
    foreach ($saved in $Snapshot.States) {
        $method = 'supplied-legacy'
        if ($saved.VirtualModeAware) { $method = 'supplied-virtual' }
        $state = ConvertTo-CurrentState $saved $Snapshot.Adapters $hardware
        $detached = $saved.Paths.Length - $state.Paths.Length
        $code = Invoke-Supply $state
        Write-Message "Kayıtlı düzen uygulanıyor ($method, kod $code)"
        if ($code -ne 0) { continue }
        $differences = @(Wait-SavedLayout $Snapshot)
        if ($differences.Count -eq 0) { return New-RestoreResult 'restored' $method $differences 0 }
        if (Test-Acceptable $differences $detached) { return New-RestoreResult 'partial' $method $differences 0 }
    }

    $fallbacks = @('database-current', 'extend')
    $fallbacks += @(Get-ExtendArguments | ForEach-Object { "displayswitch $_" })
    foreach ($method in $fallbacks) {
        if ($method -eq 'database-current') { $fallbackCode = [PerdeonRescue.Ccd]::ApplyTopology([PerdeonRescue.Ccd]::SdcUseDatabaseCurrent) }
        elseif ($method -eq 'extend') { $fallbackCode = [PerdeonRescue.Ccd]::ApplyTopology([PerdeonRescue.Ccd]::SdcTopologyExtend) }
        else { $fallbackCode = [int](-not (Invoke-DisplaySwitch $method.Substring(14))) }
        Write-Message "Yedek yöntem deneniyor ($method, kod $fallbackCode)"
        if ($fallbackCode -ne 0) { continue }
        $differences = @(Wait-SavedLayout $Snapshot)
        if ($differences.Count -eq 0) { return New-RestoreResult 'restored' $method $differences 0 }
        if (Test-Acceptable $differences $detached) { return New-RestoreResult 'partial' $method $differences 0 }
    }
    return New-RestoreResult 'failed' 'none' $differences $code
}

function Test-Restored($Result) { return @('already-ok', 'restored') -contains $Result.Outcome }

# --------------------------------------------------------------------------------------------
# Watch
# --------------------------------------------------------------------------------------------

function Open-ParentProcess([int]$Id) {
    # An open handle keeps the PID from being recycled while we watch it.
    try {
        $process = [Diagnostics.Process]::GetProcessById($Id)
        $null = $process.Handle
        return $process
    } catch { return $null }
}

function Test-ParentAlive([int]$Id, $Process) {
    if ($Process) { try { return -not $Process.HasExited } catch { $null = $_ } }
    return [bool](Get-Process -Id $Id -ErrorAction SilentlyContinue)
}

function Invoke-WatchRescue([string]$RunDir, $Snapshot, [string]$Reason) {
    Write-Message "Devreye giriliyor: $Reason"
    # Nothing that goes wrong with the daemon may keep the displays from being restored.
    $daemon = 'failed'
    try { $daemon = Stop-TestDaemon $RunDir } catch { Write-Message "Test süreci denetlenemedi: $(Get-ErrorText $_)" 'warn' }
    $attempt = 0
    $limit = 3
    do {
        $attempt++
        try { $result = Invoke-Restore $Snapshot }
        catch {
            Write-Message "Geri yükleme hatası: $(Get-ErrorText $_)" 'error'
            $result = New-RestoreResult 'failed' 'none' @() 1
        }
        if ($result.Outcome -ne 'failed') { break }
        # A locked screen denies access; keep trying for about five minutes until it is unlocked.
        if ($result.Code -eq $ErrorAccessDenied -or (Get-NativeState $false).Error -eq $ErrorAccessDenied) { $limit = 60 }
        if ($attempt -lt $limit) { Start-Sleep -Seconds 5 }
    } while ($attempt -lt $limit)

    Write-Differences $result.Differences
    $verify = $ExitOk
    if ($result.Outcome -eq 'failed') { $verify = $ExitFailure }
    if ($result.Differences.Count -gt 0) { $verify = $ExitDiffers }
    Write-StateFile (Join-Path $RunDir 'rescued') @(
        "reason=$Reason"
        "outcome=$($result.Outcome)"
        "method=$($result.Method)"
        "daemon=$daemon"
        "verify=$verify"
        "attempts=$attempt"
        "time_utc=$(Get-UtcStamp)"
    )
    Write-Message "Sonuç: $($result.Outcome) ($($result.Method)), doğrulama $verify"
    if (Test-Restored $result) { return $ExitOk }
    return $ExitFailure
}

function Invoke-Watch([string]$RunDir, [int]$WatchedPid, [int]$Timeout) {
    $snapshot = Read-Snapshot $RunDir
    $done = Join-Path $RunDir 'done'
    $parent = $null
    if ($WatchedPid -gt 0) { $parent = Open-ParentProcess $WatchedPid }

    # From here on only the log is written: the parent's console or pipe may vanish any moment.
    $script:LogFile = Join-Path $RunDir 'watch.log'
    $script:Silent = $true
    $detached = [PerdeonRescue.Desktop]::LeaveSharedConsole()
    $diesWithJob = [PerdeonRescue.Desktop]::DiesWithJob()
    if ($diesWithJob) {
        Write-Message 'UYARI: Bu süreç, üst süreçle birlikte sonlandırılan bir iş nesnesinde çalışıyor; bağımsız kurtarma garanti edilemez.'
    }
    Write-Message "Nöbet başladı: PID $PID, izlenen PID $WatchedPid, süre sınırı $Timeout sn, konsoldan ayrıldı: $detached"
    Write-StateFile (Join-Path $RunDir 'watch.ready') @(
        "pid=$PID"
        "parent_pid=$WatchedPid"
        "timeout_sec=$Timeout"
        "kill_on_job_close=$([int]$diesWithJob)"
        "time_utc=$(Get-UtcStamp)"
    )

    $elapsed = [Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        $reason = ''
        if ($WatchedPid -gt 0 -and -not (Test-ParentAlive $WatchedPid $parent)) { $reason = 'parent-exited' }
        elseif ($Timeout -gt 0 -and $elapsed.Elapsed.TotalSeconds -ge $Timeout) { $reason = 'timeout' }
        # Checked after the parent: a harness that finishes writes 'done' and then exits.
        if (Test-Path -LiteralPath $done) {
            Write-Message 'Test normal tamamlandı; işlem yapılmadı.'
            return $ExitOk
        }
        if ($reason) { return Invoke-WatchRescue $RunDir $snapshot $reason }
        Start-Sleep -Milliseconds $PollMs
    }
}

# --------------------------------------------------------------------------------------------
# Emergency
# --------------------------------------------------------------------------------------------

function Stop-LeftoverDaemons {
    $folders = @($Dir.Trim().TrimEnd('"') | Where-Object { $_ })
    if ($folders.Count -eq 0) { $folders = @(Get-RunDirectories 'daemon.pid') }
    foreach ($folder in $folders) { $null = Stop-TestDaemon $folder }
    foreach ($process in @(Get-Process -Name 'perdeon', 'perdeonw' -ErrorAction SilentlyContinue)) {
        Write-Message "Perdeon hâlâ çalışıyor (PID $($process.Id)) ve ekran düzenini yeniden değiştirebilir. Gerekirse Görev Yöneticisi'nden kapatın." 'warn'
    }
}

$ManualHint = "Görüntü hâlâ düzelmediyse Windows tuşu + P'ye basıp Genişlet'i seçin."

function Invoke-EmergencyWithoutCcd {
    Write-Message 'Windows ekran arabirimi kullanılamıyor; DisplaySwitch.exe ile deneniyor.' 'warn'
    if (-not (Invoke-DisplaySwitch (@(Get-ExtendArguments)[0]))) {
        Write-Message "DisplaySwitch.exe bulunamadı. $ManualHint" 'error'
        return $ExitFailure
    }
    Write-Message "Genişletilmiş görünüm istendi. Sonuç bu modda doğrulanamıyor. $ManualHint" 'ok'
    return $ExitOk
}

function Test-SafeLayout([int]$AttachedCount) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        $layout = @()
        try { $layout = @(Get-CurrentLayout) } catch { $null = $_ }
        $needed = [Math]::Min(2, [Math]::Max(1, $AttachedCount))
        $mirrored = @($layout | Where-Object { $_.Mirrors -gt 0 })
        if ($layout.Count -ge $needed -and $mirrored.Count -eq 0) { return $true }
        if ($watch.ElapsedMilliseconds -ge $SettleMs) { return $false }
        Start-Sleep -Milliseconds 250
    }
}

function Invoke-Emergency {
    if (-not $FullLanguage) { return Invoke-EmergencyWithoutCcd }
    try {
        Add-Type -TypeDefinition $NativeSource -IgnoreWarnings
        $null = [PerdeonRescue.Desktop]::ReleasePointer()
        $hardware = Get-Hardware
    } catch {
        Write-Message (Get-ErrorText $_) 'warn'
        return Invoke-EmergencyWithoutCcd
    }
    $attached = @($hardware.Targets).Count
    if ($null -eq $hardware.Targets) { $attached = 2 }

    # "Extend" is refused with a single monitor, where the last known layout is the safe one.
    $methods = @('extend')
    $methods += @(Get-ExtendArguments)
    $methods += 'database-current'
    if ($attached -lt 2) { $methods = @('current', 'database-current') + @(Get-ExtendArguments) }
    foreach ($method in $methods) {
        $code = 0
        if ($method -eq 'extend') { $code = [PerdeonRescue.Ccd]::ApplyTopology([PerdeonRescue.Ccd]::SdcTopologyExtend) }
        elseif ($method -eq 'database-current') { $code = [PerdeonRescue.Ccd]::ApplyTopology([PerdeonRescue.Ccd]::SdcUseDatabaseCurrent) }
        elseif ($method -ne 'current') { $code = [int](-not (Invoke-DisplaySwitch $method)) }
        if ($code -ne 0) {
            Write-Message "Yöntem uygulanamadı ($method, kod $code)." 'warn'
            continue
        }
        if (Test-SafeLayout $attached) {
            foreach ($display in @(Get-CurrentLayout)) { Write-Message (Format-Display $display) }
            Write-Message 'Acil kurtarma tamamlandı: ekranlar açık, yansıtma kapalı.' 'ok'
            return $ExitOk
        }
    }
    Write-Message "Güvenli ekran düzeni doğrulanamadı. $ManualHint" 'error'
    return $ExitFailure
}

# --------------------------------------------------------------------------------------------
# Self test: reads and validates, never changes anything
# --------------------------------------------------------------------------------------------

function Get-StateProblem($State) {
    foreach ($path in $State.Paths) {
        $wanted = @(
            @([PerdeonRescue.Ccd]::GetSourceModeIndex($path), [PerdeonRescue.Ccd]::ModeTypeSource, $path.SourceAdapter, $path.SourceId),
            @([PerdeonRescue.Ccd]::GetTargetModeIndex($path), [PerdeonRescue.Ccd]::ModeTypeTarget, $path.TargetAdapter, $path.TargetId)
        )
        foreach ($item in $wanted) {
            if ($item[0] -lt 0 -or $item[0] -ge $State.Modes.Length) { return "mode index $($item[0]) of $($State.Modes.Length)" }
            $mode = $State.Modes[$item[0]]
            if ($mode.InfoType -ne $item[1] -or $mode.Adapter -ne $item[2] -or $mode.Id -ne $item[3]) { return "mode $($item[0]) does not belong to its path" }
        }
    }
    return ''
}

function Invoke-SelfTest {
    $script:SelfTestFailed = 0
    function Test-Step([string]$Name, [string]$Problem) {
        if ($Problem) {
            $script:SelfTestFailed++
            Write-Message "KALDI  $Name - $Problem" 'error'
        } else { Write-Message "GEÇTİ  $Name" }
    }

    $encoding = ''
    if ([int][char]'ş' -ne 351 -or 'ığ'.Length -ne 2) { $encoding = 'dosya UTF-8 BOM ile kaydedilmemiş' }
    Test-Step 'dosya kodlaması' $encoding
    Test-Step 'yapı boyutları' ([PerdeonRescue.Ccd]::CheckLayout())

    foreach ($aware in $false, $true) {
        $state = Get-NativeState $aware
        $problem = "hata kodu $($state.Error)"
        if ($state.Error -eq 0) { $problem = Get-StateProblem $state }
        Test-Step "ekran sorgusu (sanal kip: $aware)" $problem
        if ($state.Error -ne 0) { continue }
        $code = [PerdeonRescue.Ccd]::Supply($state, [PerdeonRescue.Ccd]::SdcValidate)
        $problem = ''
        if ($code -ne 0) { $problem = "hata kodu $code" }
        Test-Step "geri yükleme ön denetimi (sanal kip: $aware)" $problem
        $nameless = @([PerdeonRescue.Ccd]::GetAdapters($state) | Where-Object { -not [PerdeonRescue.Ccd]::GetAdapterPath($_) })
        $problem = ''
        if ($nameless.Count -gt 0) { $problem = "$($nameless.Count) bağdaştırıcının yolu okunamadı" }
        Test-Step "bağdaştırıcı kimliği (sanal kip: $aware)" $problem
    }

    $folder = Join-Path ([System.IO.Path]::GetTempPath()) ('perdeon-rescue-selftest-' + [Guid]::NewGuid().ToString('N'))
    try {
        $problem = ''
        try {
            New-Snapshot $folder
            $snapshot = Read-Snapshot $folder
            $differences = @(Compare-Layout $snapshot.Layout (Get-CurrentLayout))
            if ($snapshot.Layout.Count -eq 0) { $problem = 'kayıtta ekran yok' }
            if ($differences.Count -gt 0) { $problem = "$($differences.Count) fark"; Write-Differences $differences }
            foreach ($display in $snapshot.Layout) { Write-Message "       $(Format-Display $display)" }
        } catch { $problem = Get-ErrorText $_ }
        Test-Step 'kayıt ve karşılaştırma' $problem
    } finally {
        if (Test-Path -LiteralPath $folder) { Remove-Item -LiteralPath $folder -Recurse -Force }
    }
    Write-Message "Windows'un hatırladığı görünüm: $(Get-TopologyName (Get-SavedTopologyId))"
    if ($script:SelfTestFailed -gt 0) { return $ExitFailure }
    return $ExitOk
}

# --------------------------------------------------------------------------------------------
# Entry point
# --------------------------------------------------------------------------------------------

function ConvertTo-Number([string]$Text, [string]$Name) {
    if ($Text -eq '') { return 0 }
    if ($Text -notmatch '^[1-9]\d{0,8}$') { Show-Usage "$Name pozitif bir tam sayı olmalı: $Text" }
    return [int]$Text
}

function Invoke-Main {
    if ($Action -eq '') { Show-Usage 'İşlem belirtilmedi.' }
    if (@('snapshot', 'restore', 'verify', 'watch', 'emergency', 'selftest') -notcontains $Action) { Show-Usage "Bilinmeyen işlem: $Action" }
    if ($ExtraArguments.Count -gt 0) { Show-Usage "Bilinmeyen seçenek: $($ExtraArguments[0])" }
    $watchedPid = ConvertTo-Number $ParentPid '-ParentPid'
    $timeout = ConvertTo-Number $TimeoutSec '-TimeoutSec'
    if ($Action -eq 'watch' -and $watchedPid -eq 0 -and $timeout -eq 0) { Show-Usage 'watch için -ParentPid veya -TimeoutSec gerekli.' }

    if ($Action -eq 'emergency') {
        try { Stop-LeftoverDaemons } catch { Write-Message "Test süreci denetlenemedi: $(Get-ErrorText $_)" 'warn' }
        return Invoke-Emergency
    }

    Initialize-Native
    if ($Action -eq 'selftest') { return Invoke-SelfTest }

    $runDir = Resolve-RunDirectory
    if ($Action -eq 'watch') { return Invoke-Watch $runDir $watchedPid $timeout }

    if ($Action -eq 'snapshot') {
        New-Snapshot $runDir
        $snapshot = Read-Snapshot $runDir
        $differences = @(Compare-Layout $snapshot.Layout (Get-CurrentLayout))
        if ($differences.Count -gt 0) {
            Write-Differences $differences
            throw 'Kayıt sırasında ekran düzeni değişti. Yeniden deneyin.'
        }
        foreach ($display in $snapshot.Layout) { Write-Message (Format-Display $display) }
        Write-Message "Ekran düzeni kaydedildi: $runDir" 'ok'
        return $ExitOk
    }

    $snapshot = Read-Snapshot $runDir
    if ($Action -eq 'verify') {
        $differences = @(Compare-Layout $snapshot.Layout (Get-CurrentLayout))
        $topology = Get-SavedTopologyId
        if ($snapshot.TopologyId -ne 0 -and $topology -ne 0 -and $topology -ne $snapshot.TopologyId) {
            Write-Message "UYARI Windows'un hatırladığı görünüm değişmiş: kayıtta $(Get-TopologyName $snapshot.TopologyId), şimdi $(Get-TopologyName $topology). Yeniden başlatınca düzen değişebilir." 'warn'
        }
        if ($differences.Count -gt 0) {
            Write-Message 'Ekran düzeni kayıttan farklı:' 'warn'
            Write-Differences $differences
            return $ExitDiffers
        }
        Write-Message 'Ekran düzeni kayıtla aynı.' 'ok'
        return $ExitOk
    }

    if (Get-TestDaemon $runDir) {
        Write-Message 'Test süreci hâlâ çalışıyor ve ekran düzenini yeniden değiştirebilir. Kapatmak için acil kurtarmayı çalıştırın: -Action emergency' 'warn'
    }
    $result = Invoke-Restore $snapshot
    if (Test-Restored $result) {
        Write-Message 'Ekran düzeni kayıttaki haline döndü.' 'ok'
        return $ExitOk
    }
    Write-Differences $result.Differences
    if ($result.Outcome -eq 'partial') { Write-Message "Ekranlar açık, ancak düzen kayıtla birebir aynı değil (yöntem: $($result.Method))." 'error' }
    else { Write-Message "Ekran düzeni geri yüklenemedi (Windows hata kodu $($result.Code)). Acil kurtarmayı çalıştırın: -Action emergency. $ManualHint" 'error' }
    return $ExitFailure
}

Initialize-Output
$exitCode = $ExitFailure
try { $exitCode = Invoke-Main }
catch { Write-Message "Hata: $(Get-ErrorText $_)" 'error' }

# After leaving a shared console the PowerShell host must not touch it again on the way out.
if ($Action -eq 'watch' -and $FullLanguage) { [Environment]::Exit($exitCode) }
exit $exitCode
