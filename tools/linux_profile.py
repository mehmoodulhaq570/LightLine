#!/usr/bin/env python3
"""Where LightLine's CPU time goes on Linux while typing (throwaway)."""
import importlib.util
import os
import subprocess
import sys
import time

spec = importlib.util.spec_from_file_location("linux_perf", os.path.join(os.path.dirname(os.path.abspath(__file__)), "linux_perf.py"))
perf = importlib.util.module_from_spec(spec)
spec.loader.exec_module(perf)


def threads(run):
    times = {}
    tasks = "/proc/%d/task" % run.program.pid
    for task in os.listdir(tasks):
        with open("%s/%s/schedstat" % (tasks, task)) as f, open("%s/%s/comm" % (tasks, task)) as name:
            times[task] = (name.read().strip(), int(f.read().split()[0]) / 1e6)
    return times


def main():
    exe = os.path.abspath(sys.argv[1])
    server = subprocess.Popen(["Xvfb", perf.DISPLAY, "-screen", "0", "1400x940x24", "-nolisten", "tcp"])
    time.sleep(1)
    run = perf.Run(exe)
    try:
        run.start()
        perf.x(run.env, "xdotool", "windowfocus", "--sync", run.window)
        time.sleep(2)
        perf.x(run.env, "xdotool", "key", "ctrl+Home", "End", "Return")
        for what, text in (("letters", "x" * 200), ("words", ("let value = 1; " * 14)[:200]), ("spaces", " " * 200)):
            before = threads(run)
            perf.x(run.env, "xdotool", "type", "--delay", "20", text)
            time.sleep(0.3)
            after = threads(run)
            print("== %s: CPU ms per key by thread" % what)
            for task, (name, spent) in sorted(after.items(), key=lambda item: -item[1][1]):
                used = (spent - before.get(task, (name, 0))[1]) / 200
                if used > 0.005:
                    print("   %-18s %.3f" % (name, used))
            perf.x(run.env, "xdotool", "key", "Escape", "Return")
            time.sleep(0.5)
        record = subprocess.Popen(["sudo", "perf", "record", "-F", "4999", "--call-graph", "fp", "-p",
                                   str(run.program.pid), "-o", "/tmp/perf.data"],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1)
        perf.x(run.env, "xdotool", "type", "--delay", "20", ("let value = 1; " * 27)[:400])
        subprocess.run(["sudo", "pkill", "-INT", "-x", "perf"])
        record.wait(30)
    finally:
        run.end()
        server.kill()
    for title, arguments in (
        ("by symbol", ["--no-children", "-g", "none", "-s", "comm,sym"]),
        ("with what they call", ["--children", "-g", "none", "-s", "sym"]),
        ("callers", ["--no-children", "-g", "caller,0.5,callee,function,percent", "--max-stack", "12", "-s", "sym"]),
    ):
        print("==== " + title, flush=True)
        shown = subprocess.run(["sudo", "perf", "report", "--stdio", "-i", "/tmp/perf.data", "--percent-limit", "0.7"] + arguments,
                               capture_output=True, text=True).stdout
        print("\n".join(line[:190] for line in shown.splitlines() if line.strip())[:16000], flush=True)


if __name__ == "__main__":
    main()
