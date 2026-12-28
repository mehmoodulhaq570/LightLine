import os, subprocess, sys, time
sys.path.insert(0, "tools")
import linux_perf as p

server = subprocess.Popen(["Xvfb", p.DISPLAY, "-screen", "0", "1400x940x24", "-nolisten", "tcp"])
time.sleep(1)
run = p.Run(os.path.abspath(sys.argv[1]))
run.start()
p.x(run.env, "xdotool", "windowfocus", "--sync", run.window)
time.sleep(2)
p.x(run.env, "xdotool", "type", "--delay", "20", "let a = 1; ")
p.x(run.env, "xdotool", "windowunmap", run.window)
pid = run.program.pid


def switches():
    got = {}
    for task in os.listdir("/proc/%d/task" % pid):
        try:
            with open("/proc/%d/task/%s/status" % (pid, task)) as f:
                text = f.read()
            with open("/proc/%d/task/%s/comm" % (pid, task)) as f:
                name = f.read().strip()
        except OSError:
            continue
        got[task] = (name, [int(l.split()[1]) for l in text.splitlines() if "ctxt_switches" in l])
    return got


began, before = time.monotonic(), switches()
print("threads:", {task: name for task, (name, _) in before.items()}, "main", pid, flush=True)
while time.monotonic() - began < 40:
    time.sleep(0.5)
    now = switches()
    for task, (name, counts) in now.items():
        old = before.get(task, (name, [0, 0]))[1]
        if counts != old:
            print("%5.1f s: %s %s voluntary +%d, other +%d" % (time.monotonic() - began, task, name, counts[0] - old[0], counts[1] - old[1]))
    for task in set(before) - set(now):
        print("%5.1f s: %s %s ended" % (time.monotonic() - began, task, before[task][0]))
    before = now
print("--- strace", flush=True)
subprocess.run(["sudo", "timeout", "20", "strace", "-f", "-tt", "-p", str(pid)], stderr=subprocess.STDOUT)
run.end()
server.kill()
