# Mutes one running program in the Windows volume mixer, or lets it be heard again. The game's own
# recording (`horizon-ctl audio record`) is taken before this, so a test can check sounds in silence.
#
#   mute_game.ps1 -Id 1234          prints "muted 1" once Windows confirms it
#   mute_game.ps1 -Id 1234 -Undo    prints "muted 0"
param([Parameter(Mandatory)][int]$Id, [switch]$Undo)
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Mixer {
    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class DeviceEnumerator { }
    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDevices { int EnumAudioEndpoints(int flow, int states, out IDeviceList list); }
    [ComImport, Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDeviceList { int GetCount(out int n); int Item(int i, out IDevice device); }
    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDevice { int Activate(ref Guid id, int context, IntPtr p, [MarshalAs(UnmanagedType.IUnknown)] out object o); }
    [ComImport, Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IManager { int A(); int B(); int GetSessionEnumerator(out ISessions sessions); }
    [ComImport, Guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ISessions { int GetCount(out int n); int GetSession(int i, [MarshalAs(UnmanagedType.IUnknown)] out object session); }
    [ComImport, Guid("bfb7ff88-7239-4fc9-8fa2-07c950be9c6d"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ISession {
        int A(); int B(); int C(); int D(); int E(); int F(); int G(); int H(); int I(); int J(); int K();
        int GetProcessId(out uint id);
    }
    [ComImport, Guid("87CE5498-68D6-44E5-9215-6DA47EF883D8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IVolume {
        int SetMasterVolume(float v, ref Guid c); int GetMasterVolume(out float v);
        int SetMute([MarshalAs(UnmanagedType.Bool)] bool mute, ref Guid c); int GetMute([MarshalAs(UnmanagedType.Bool)] out bool mute);
    }
    // Every sound session of the program on every device in use. {sessions, muted ones}
    public static int[] Set(uint id, bool mute) {
        int found = 0, muted = 0, devices;
        IDeviceList list;
        Marshal.ThrowExceptionForHR(((IDevices)new DeviceEnumerator()).EnumAudioEndpoints(0, 1, out list));
        list.GetCount(out devices);
        for (int d = 0; d < devices; d++) {
            IDevice device; object o; ISessions sessions; int n;
            list.Item(d, out device);
            Guid manager = typeof(IManager).GUID, none = Guid.Empty;
            if (device.Activate(ref manager, 23, IntPtr.Zero, out o) != 0) continue;
            if (((IManager)o).GetSessionEnumerator(out sessions) != 0) continue;
            sessions.GetCount(out n);
            for (int i = 0; i < n; i++) {
                object s; uint owner; bool now;
                if (sessions.GetSession(i, out s) != 0) continue;
                ((ISession)s).GetProcessId(out owner);
                if (owner != id) continue;
                Marshal.ThrowExceptionForHR(((IVolume)s).SetMute(mute, ref none));
                Marshal.ThrowExceptionForHR(((IVolume)s).GetMute(out now));
                found++;
                if (now) muted++;
            }
        }
        return new[] { found, muted };
    }
}
'@
$found, $muted = [Mixer]::Set($Id, -not $Undo)
if ($found -eq 0) { "no sound session"; exit 1 }
if (-not $Undo -and $muted -ne $found) { "only $muted of $found muted"; exit 1 }
"muted $muted"
