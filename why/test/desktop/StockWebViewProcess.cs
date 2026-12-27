// Test-only launch on the same Windows account, window station, and desktop.
// No UAC, registry policy, application manifest, or directory permissions are changed.
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using Microsoft.Win32.SafeHandles;

public sealed class StockWebViewProcess : IDisposable
{
    private const string Medium = "S-1-16-8192";
    private const string High = "S-1-16-12288";
    private const uint Query = 0x0008;
    private const int TokenOwner = 4;
    private const int TokenDefaultDacl = 6;
    private const int TokenSessionId = 12;
    private const int TokenElevationType = 18;
    private const int TokenLinkedToken = 19;
    private const int TokenIntegrityLevel = 25;
    private const int ElevationFull = 2;
    private const int ElevationLimited = 3;
    private const uint SeGroupIntegrity = 0x0020;

    [StructLayout(LayoutKind.Sequential)]
    private struct Label { public IntPtr Sid; public uint Attributes; }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct StartupInfo
    {
        public int Size;
        public string Reserved, Desktop, Title;
        public int X, Y, XSize, YSize, XChars, YChars, Fill, Flags;
        public short ShowWindow, ReservedSize;
        public IntPtr ReservedBytes, Input, Output, Error;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessInfo { public IntPtr Process, Thread; public int Pid, Tid; }

    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool OpenProcessToken(IntPtr process, uint access, out SafeAccessTokenHandle token);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool GetTokenInformation(SafeAccessTokenHandle token, int kind, IntPtr value, int len, out int size);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool SetTokenInformation(SafeAccessTokenHandle token, int kind, IntPtr value, int len);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool DuplicateTokenEx(SafeAccessTokenHandle source, uint access, IntPtr attributes,
        int impersonationLevel, int tokenType, out SafeAccessTokenHandle duplicate);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool CreateRestrictedToken(SafeAccessTokenHandle source, uint flags, uint disableCount, [In] Label[] disabled,
        uint deleteCount, IntPtr deleted, uint restrictCount, IntPtr restricted, out SafeAccessTokenHandle token);
    [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool CreateProcessAsUserW(SafeAccessTokenHandle token, string app, StringBuilder command,
        IntPtr processAttributes, IntPtr threadAttributes, bool inheritHandles, uint flags, IntPtr environment,
        string directory, ref StartupInfo startup, out ProcessInfo process);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool CreateProcessW(string app, StringBuilder command, IntPtr processAttributes,
        IntPtr threadAttributes, bool inheritHandles, uint flags, IntPtr environment, string directory,
        ref StartupInfo startup, out ProcessInfo process);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint ResumeThread(IntPtr thread);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint WaitForSingleObject(IntPtr handle, uint ms);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetExitCodeProcess(IntPtr process, out int code);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool TerminateProcess(IntPtr process, uint code);
    [DllImport("kernel32.dll")]
    private static extern bool CloseHandle(IntPtr handle);

    private static Win32Exception Failed(string operation)
    {
        int code = Marshal.GetLastWin32Error();
        return new Win32Exception(code, operation + ": Win32 " + code + " (" + new Win32Exception(code).Message + ")");
    }

    private static SafeAccessTokenHandle Token(IntPtr process, uint access)
    {
        SafeAccessTokenHandle token;
        if (!OpenProcessToken(process, access, out token)) throw Failed("OpenProcessToken");
        return token;
    }

    private static string Integrity(SafeAccessTokenHandle token)
    {
        int size;
        if (GetTokenInformation(token, TokenIntegrityLevel, IntPtr.Zero, 0, out size) || Marshal.GetLastWin32Error() != 122)
            throw Failed("GetTokenInformation (size)");
        IntPtr label = Marshal.AllocHGlobal(size);
        try
        {
            if (!GetTokenInformation(token, TokenIntegrityLevel, label, size, out size)) throw Failed("GetTokenInformation");
            return new SecurityIdentifier(Marshal.ReadIntPtr(label)).Value;
        }
        finally { Marshal.FreeHGlobal(label); }
    }

    public static string RunnerIntegrity()
    {
        using (var runner = Process.GetCurrentProcess())
        using (var token = Token(runner.Handle, Query))
            return Integrity(token);
    }

    private static void UseSid(string value, Action<IntPtr, int> action)
    {
        var sid = new SecurityIdentifier(value);
        var bytes = new byte[sid.BinaryLength];
        sid.GetBinaryForm(bytes, 0);
        var pinned = GCHandle.Alloc(bytes, GCHandleType.Pinned);
        try { action(pinned.AddrOfPinnedObject(), bytes.Length); }
        finally { pinned.Free(); }
    }

    private static SafeAccessTokenHandle Lower(SafeAccessTokenHandle source)
    {
        SafeAccessTokenHandle token = null;
        UseSid("S-1-5-32-544", (administrators, _) => {
            const uint DisableMaxPrivilege = 1;
            // Keep the account and logon SID; deny the Administrators SID and strip elevated privileges.
            if (!CreateRestrictedToken(source, DisableMaxPrivilege, 1, new[] { new Label { Sid = administrators } },
                0, IntPtr.Zero, 0, IntPtr.Zero, out token)) throw Failed("CreateRestrictedToken");
        });
        try
        {
            UseSid(Medium, (sid, length) => {
                int size = Marshal.SizeOf(typeof(Label));
                IntPtr buffer = Marshal.AllocHGlobal(size + length);
                try
                {
                    IntPtr copy = IntPtr.Add(buffer, size);
                    var bytes = new byte[length];
                    Marshal.Copy(sid, bytes, 0, length);
                    Marshal.Copy(bytes, 0, copy, length);
                    Marshal.StructureToPtr(new Label { Sid = copy, Attributes = SeGroupIntegrity }, buffer, false);
                    if (!SetTokenInformation(token, TokenIntegrityLevel, buffer, size + length)) throw Failed("SetTokenInformation");
                }
                finally { Marshal.FreeHGlobal(buffer); }
            });
            OwnWhatItMakes(token);
            return token;
        }
        catch { token.Dispose(); throw; }
    }

    // An elevated token makes objects that belong to Administrators and that only they and the system may open. The
    // child has no Administrators, so it could not open its own processes and COM objects. As in a standard user's
    // token, they belong to the account.
    private static void OwnWhatItMakes(SafeAccessTokenHandle token)
    {
        string account;
        using (var identity = new WindowsIdentity(token.DangerousGetHandle())) account = identity.User.Value;
        UseSid(account, (sid, _) => SetPointer(token, TokenOwner, sid));
        const int GenericAll = 0x10000000;
        var acl = new DiscretionaryAcl(false, false, 2);
        foreach (string who in new[] { account, "S-1-5-18" })
            acl.AddAccess(AccessControlType.Allow, new SecurityIdentifier(who), GenericAll,
                InheritanceFlags.None, PropagationFlags.None);
        var bytes = new byte[acl.BinaryLength];
        acl.GetBinaryForm(bytes, 0);
        var pinned = GCHandle.Alloc(bytes, GCHandleType.Pinned);
        try { SetPointer(token, TokenDefaultDacl, pinned.AddrOfPinnedObject()); }
        finally { pinned.Free(); }
    }

    // TOKEN_OWNER and TOKEN_DEFAULT_DACL each hold one pointer.
    private static void SetPointer(SafeAccessTokenHandle token, int kind, IntPtr value)
    {
        IntPtr buffer = Marshal.AllocHGlobal(IntPtr.Size);
        try
        {
            Marshal.WriteIntPtr(buffer, value);
            if (!SetTokenInformation(token, kind, buffer, IntPtr.Size)) throw Failed("SetTokenInformation(" + kind + ")");
        }
        finally { Marshal.FreeHGlobal(buffer); }
    }

    private static IntPtr TokenScalar(SafeAccessTokenHandle token, int kind, bool pointer = false)
    {
        int length = pointer ? IntPtr.Size : sizeof(int);
        IntPtr buffer = Marshal.AllocHGlobal(length);
        try
        {
            int returned;
            if (!GetTokenInformation(token, kind, buffer, length, out returned))
                throw Failed("GetTokenInformation(" + kind + ")");
            if (returned != length) throw new InvalidOperationException("Unexpected token information size.");
            return pointer ? Marshal.ReadIntPtr(buffer) : new IntPtr(Marshal.ReadInt32(buffer));
        }
        finally { Marshal.FreeHGlobal(buffer); }
    }

    // Comparison only: use the current hosted account's OS-issued, non-elevated half, or fail without fallback.
    private static bool IsHosted()
    {
        return Environment.GetEnvironmentVariable("GITHUB_ACTIONS") == "true" &&
            Environment.GetEnvironmentVariable("RUNNER_ENVIRONMENT") == "github-hosted";
    }

    private static void VerifyLinkedMedium(SafeAccessTokenHandle candidate, SafeAccessTokenHandle caller, int session)
    {
        if (TokenScalar(candidate, TokenElevationType).ToInt32() != ElevationLimited ||
            TokenScalar(candidate, TokenSessionId).ToInt32() != session || session == 0 ||
            Integrity(candidate) != Medium)
            throw new InvalidOperationException("Expected an OS-issued limited medium token in the same interactive session.");
        using (var child = new WindowsIdentity(candidate.DangerousGetHandle()))
        using (var parent = new WindowsIdentity(caller.DangerousGetHandle()))
        {
            if (parent.User == null || !parent.User.Equals(child.User) ||
                new WindowsPrincipal(child).IsInRole(WindowsBuiltInRole.Administrator))
                throw new InvalidOperationException("Expected the same account without an active Administrators membership.");
        }
    }

    private static SafeAccessTokenHandle LinkedMedium(SafeAccessTokenHandle caller, int session)
    {
        if (!IsHosted() || Integrity(caller) != High ||
            TokenScalar(caller, TokenElevationType).ToInt32() != ElevationFull || session == 0)
            throw new InvalidOperationException("No existing UAC split token on this interactive hosted runner.");
        using (var linked = new SafeAccessTokenHandle(TokenScalar(caller, TokenLinkedToken, true)))
        {
            VerifyLinkedMedium(linked, caller, session);
            SafeAccessTokenHandle primary;
            const uint LaunchAccess = 0x0001 | 0x0002 | Query; // assign primary, duplicate, query
            const int SecurityImpersonation = 2, TokenPrimary = 1;
            if (!DuplicateTokenEx(linked, LaunchAccess, IntPtr.Zero, SecurityImpersonation, TokenPrimary, out primary))
                throw Failed("DuplicateTokenEx(linked medium)");
            return primary;
        }
    }

    private ProcessInfo info;
    private bool exited;
    public int Pid { get { return info.Pid; } }
    public string DesktopIntegrity { get; private set; }

    public StockWebViewProcess(string executable, string directory) : this(executable, directory, false) { }

    public StockWebViewProcess(string executable, string directory, bool linkedMedium)
    {
        using (var runner = Process.GetCurrentProcess())
        using (var query = Token(runner.Handle, Query))
        {
            var startup = new StartupInfo { Size = Marshal.SizeOf(typeof(StartupInfo)) };
            var command = new StringBuilder("\"" + executable + "\"");
            // No extra handles or desktop ACLs. A suspended child cannot start WebView2 before we check its token.
            const uint CreateSuspended = 0x0004;
            string il = Integrity(query);
            if (linkedMedium)
            using (var caller = Token(runner.Handle, Query | 0x0002))
            using (var linked = LinkedMedium(caller, runner.SessionId))
            {
                if (!CreateProcessAsUserW(linked, executable, command,
                    IntPtr.Zero, IntPtr.Zero, false, CreateSuspended, IntPtr.Zero, directory, ref startup, out info))
                    throw Failed("CreateProcessAsUserW(linked medium)");
            }
            else if (il == Medium)
            {
                if (!CreateProcessW(executable, command, IntPtr.Zero, IntPtr.Zero, false, CreateSuspended, IntPtr.Zero,
                    directory, ref startup, out info))
                    throw Failed("CreateProcessW");
            }
            else if (il == High)
            using (var source = Token(runner.Handle, 0x008f)) // ADJUST_DEFAULT, QUERY, IMPERSONATE, DUPLICATE, ASSIGN_PRIMARY
            using (var lowered = Lower(source))
            {
                if (!CreateProcessAsUserW(lowered, executable, command,
                    IntPtr.Zero, IntPtr.Zero, false, CreateSuspended, IntPtr.Zero, directory, ref startup, out info))
                    throw Failed("CreateProcessAsUserW");
            }
            else throw new InvalidOperationException("Unsupported launcher integrity: " + il);
        }
        try
        {
            using (var child = Token(info.Process, Query | 0x0002))
            using (var identity = new WindowsIdentity(child.DangerousGetHandle()))
            {
                DesktopIntegrity = Integrity(child);
                if (DesktopIntegrity != Medium || new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator))
                    throw new InvalidOperationException("Stock desktop did not get a standard medium-integrity token: " + DesktopIntegrity);
                if (linkedMedium)
                using (var runner = Process.GetCurrentProcess())
                using (var caller = Token(runner.Handle, Query | 0x0002))
                    VerifyLinkedMedium(child, caller, runner.SessionId);
            }
        }
        catch { Dispose(); throw; }
    }

    public int Run()
    {
        if (ResumeThread(info.Thread) == uint.MaxValue) throw Failed("ResumeThread");
        if (WaitForSingleObject(info.Process, uint.MaxValue) != 0) throw Failed("WaitForSingleObject");
        int code;
        if (!GetExitCodeProcess(info.Process, out code)) throw Failed("GetExitCodeProcess");
        exited = true;
        return code;
    }

    public void Dispose()
    {
        if (!exited) TerminateProcess(info.Process, 1);
        CloseHandle(info.Thread);
        CloseHandle(info.Process);
    }
}
