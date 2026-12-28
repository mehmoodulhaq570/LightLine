"""Alternating speed check of LightLine exes on a hidden desktop.

usage: python -I tools/perf_check.py RUNS REPO name=exe ...
   eg: python -I tools/perf_check.py 5 . v0.19.0=C:/old/lightline.exe v0.20.0=C:/new/lightline.exe

Set STARTONLY=1 and use
20 runs for startup times: 5 runs are too noisy. TYPEONLY=1 measures only typing, for many runs;
SCENARIOS=rust or markdown picks one. Give the same exe twice to see the noise. The rust scenario needs rust-analyzer.
Measures CPU cycles and startup, not key-to-screen time, and takes no screenshots.
"""
import ctypes as C, json, os, shutil, statistics, subprocess, sys, tempfile, time
from ctypes import wintypes as W

u = C.WinDLL("user32", use_last_error=True)
k = C.WinDLL("kernel32", use_last_error=True)
u.SetProcessDpiAwarenessContext.argtypes = [C.c_void_p]
u.SetProcessDpiAwarenessContext(C.c_void_p(-4))


class SI(C.Structure):
    _fields_ = [("cb", W.DWORD), ("r", W.LPWSTR), ("desktop", W.LPWSTR), ("title", W.LPWSTR),
                ("x", W.DWORD * 7), ("flags", W.DWORD), ("show", W.WORD), ("cb2", W.WORD),
                ("r2", C.c_void_p), ("h", W.HANDLE * 3)]


class PI(C.Structure):
    _fields_ = [("process", W.HANDLE), ("thread", W.HANDLE), ("pid", W.DWORD), ("tid", W.DWORD)]


ENUM = C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
for f, res, args in [
    (u.CreateDesktopW, W.HANDLE, [W.LPCWSTR, W.LPCWSTR, C.c_void_p, W.DWORD, W.DWORD, C.c_void_p]),
    (u.SetThreadDesktop, W.BOOL, [W.HANDLE]),
    (u.EnumDesktopWindows, W.BOOL, [W.HANDLE, ENUM, W.LPARAM]),
    (u.PostMessageW, W.BOOL, [W.HWND, W.UINT, W.WPARAM, W.LPARAM]),
    (u.SendMessageW, C.c_ssize_t, [W.HWND, W.UINT, W.WPARAM, W.LPARAM]),
    (u.GetWindowThreadProcessId, W.DWORD, [W.HWND, C.POINTER(W.DWORD)]),
    (u.IsWindowVisible, W.BOOL, [W.HWND]),
    (u.GetClassNameW, C.c_int, [W.HWND, W.LPWSTR, C.c_int]),
    (u.GetUpdateRect, W.BOOL, [W.HWND, C.c_void_p, W.BOOL]),
    (u.AttachThreadInput, W.BOOL, [W.DWORD, W.DWORD, W.BOOL]),
    (k.CreateProcessW, W.BOOL, [W.LPCWSTR, W.LPWSTR, C.c_void_p, C.c_void_p, W.BOOL, W.DWORD,
                                C.c_void_p, W.LPCWSTR, C.POINTER(SI), C.POINTER(PI)]),
    (k.OpenThread, W.HANDLE, [W.DWORD, W.BOOL, W.DWORD]),
    (k.QueryThreadCycleTime, W.BOOL, [W.HANDLE, C.POINTER(C.c_ulonglong)]),
    (k.QueryProcessCycleTime, W.BOOL, [W.HANDLE, C.POINTER(C.c_ulonglong)]),
    (k.TerminateProcess, W.BOOL, [W.HANDLE, W.UINT]),
    (k.WaitForSingleObject, W.DWORD, [W.HANDLE, W.DWORD]),
    (k.CloseHandle, W.BOOL, [W.HANDLE]),
]:
    f.restype, f.argtypes = res, args

# A separate desktop: nothing shows on screen and focus is never taken.
DESK = u.CreateDesktopW("llperf", None, None, 0, 0x10000000, None)
assert DESK and u.SetThreadDesktop(DESK), C.get_last_error()


def windows(pid):
    found = []

    def visit(hwnd, _):
        owner = W.DWORD()
        u.GetWindowThreadProcessId(hwnd, C.byref(owner))
        if owner.value == pid and u.IsWindowVisible(hwnd):
            name = C.create_unicode_buffer(64)
            u.GetClassNameW(hwnd, name, 64)
            found.append((hwnd, name.value))
        return True

    u.EnumDesktopWindows(DESK, ENUM(visit), 0)
    return found


def main_window(pid):
    # By class: Windows can add its own overlay windows to the process (UAC Input Indicator).
    return next((h for h, name in windows(pid) if name == "LightLineWindow"), None)


def cycles(fn, handle):
    value = C.c_ulonglong()
    assert fn(handle, C.byref(value))
    return value.value


def key(hwnd, vk, ctrl=False):
    state = (C.c_ubyte * 256)()
    state[0x11] = 0x80 if ctrl else 0
    me, ui = k.GetCurrentThreadId(), u.GetWindowThreadProcessId(hwnd, None)
    u.AttachThreadInput(me, ui, True)
    u.SetKeyboardState(state)
    u.SendMessageW(hwnd, 0x100, vk, 0)
    u.SetKeyboardState((C.c_ubyte * 256)())
    u.AttachThreadInput(me, ui, False)


def run(exe, scenario, repo):
    root = tempfile.mkdtemp(prefix="llperf-")
    ws, profile = os.path.join(root, "ws"), os.path.join(root, "appdata")
    os.makedirs(os.path.join(ws, "src"))
    os.makedirs(os.path.join(profile, "LightLine"))
    with open(os.path.join(repo, "src", "workflow.rs"), encoding="utf-8") as f:
        code = f.read()
    if scenario == "rust":
        with open(os.path.join(ws, "Cargo.toml"), "w") as f:
            f.write('[package]\nname="p"\nversion="0.1.0"\nedition="2021"\n')
        path, text = os.path.join(ws, "src", "lib.rs"), code
    else:
        path = os.path.join(ws, "notes.md")
        block = code[:6000].rsplit("\n", 1)[0]
        text = "# Notes\n\nSome text.\n\n```rust\n" + block + "\n// \n```\n"
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    with open(os.path.join(profile, "LightLine", "session.json"), "w") as f:
        json.dump({"root": ws, "active": 0, "tabs": [{"path": path}]}, f)

    os.environ["APPDATA"] = profile
    si, pi = SI(cb=C.sizeof(SI), desktop="llperf"), PI()
    started = time.perf_counter()
    assert k.CreateProcessW(exe, None, None, None, False, 0, None, ws, C.byref(si), C.byref(pi)), C.get_last_error()
    try:
        while not main_window(pi.pid):
            assert time.perf_counter() - started < 20, "no window"
            time.sleep(0.002)
        hwnd = main_window(pi.pid)
        u.SendMessageW(hwnd, 0, 0, 0)
        while u.GetUpdateRect(hwnd, None, False):
            assert time.perf_counter() - started < 20, "never painted"
            time.sleep(0.002)
        start = time.perf_counter() - started
        thread = k.OpenThread(0x1FFFFF, False, u.GetWindowThreadProcessId(hwnd, None))
        start_cycles = cycles(k.QueryThreadCycleTime, thread)
        if os.environ.get("STARTONLY"):
            return {"start ms": start * 1000, "start Mcycles": start_cycles / 1e6}
        time.sleep(12 if scenario == "rust" else 3)  # let rust-analyzer settle
        assert not any("Dialog" in name for _, name in windows(pi.pid)), "a dialog opened"
        key(hwnd, 0x23, ctrl=True)  # Ctrl+End
        if scenario == "markdown":
            key(hwnd, 0x26)  # Up, past the closing fence
            key(hwnd, 0x26)  # onto the "// " line inside the block
            key(hwnd, 0x23)  # End
        for _ in range(5):  # one-time first-key cost stays out of the figure
            u.SendMessageW(hwnd, 0x102, ord("x"), 1)
            time.sleep(0.1)
        before = cycles(k.QueryThreadCycleTime, thread)
        for i in range(200):
            u.SendMessageW(hwnd, 0x102, ord("abc de"[i % 6]), 1)
            time.sleep(0.03)
        time.sleep(1)
        per_key = (cycles(k.QueryThreadCycleTime, thread) - before) / 200
        if os.environ.get("TYPEONLY"):
            return {"Mcycles/key": per_key / 1e6}
        u.PostMessageW(hwnd, 0x8, 0, 0)  # WM_KILLFOCUS
        time.sleep(15)
        before = cycles(k.QueryProcessCycleTime, pi.process)
        time.sleep(10)
        idle = (cycles(k.QueryProcessCycleTime, pi.process) - before) / 10
        # This process's threads only, without the one Windows runs its input indicator overlay on.
        overlay = [u.GetWindowThreadProcessId(h, None) for h, name in windows(pi.pid) if name.startswith("UAC")]
        # Thread by thread: a summed total goes negative when a thread exits in between.
        counter = ("function n { $h = @{}; Get-CimInstance Win32_PerfRawData_PerfProc_Thread -Filter 'IDProcess=%d' |"
                   " Where-Object IDThread -notin @(%s) | ForEach-Object { $h[$_.IDThread] = [long]$_.ContextSwitchesPersec }; $h };"
                   " $a = n; $t = [Diagnostics.Stopwatch]::StartNew(); Start-Sleep 10; $b = n;"
                   " ($b.Keys | ForEach-Object { $b[$_] - $a[$_] } | Measure-Object -Sum).Sum / $t.Elapsed.TotalSeconds"
                   % (pi.pid, ",".join(map(str, overlay))))
        wakeups = float(subprocess.check_output(["powershell", "-NoProfile", "-Command", counter], text=True).replace(",", "."))
        return {"wakeups/s": wakeups, "start ms": start * 1000, "start Mcycles": start_cycles / 1e6,
                "Mcycles/key": per_key / 1e6, "idle Mcycles/s": idle / 1e6}
    finally:
        k.TerminateProcess(pi.process, 0)
        k.WaitForSingleObject(pi.process, 5000)
        k.CloseHandle(pi.process)
        time.sleep(1)  # the kill-on-close job ends the language server
        shutil.rmtree(root, ignore_errors=True)


runs, repo = int(sys.argv[1]), sys.argv[2]
exes = [a.split("=", 1) for a in sys.argv[3:]]
results = {}
for scenario in os.environ.get("SCENARIOS", "rust,markdown").split(","):
    for i in range(runs):
        for name, exe in exes if i % 2 == 0 else exes[::-1]:
            r = run(exe, scenario, repo)
            results.setdefault((scenario, name), []).append(r)
            print(scenario, i + 1, name, {a: round(b, 3) for a, b in r.items()}, flush=True)
print("\nmedian (min-max)")
for (scenario, name), rs in results.items():
    print(scenario, name, {m: "%.3f (%.3f-%.3f)" % (statistics.median(v), min(v), max(v))
                           for m in rs[0] for v in [[r[m] for r in rs]]})
