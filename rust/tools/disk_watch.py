"""Mac: кто обращается к диску, пока Кира отвечает. Раз в полсекунды — сколько прочитали и записали сама Кира, её окно (WebKit) и весь диск.

Строка пишется, только если что-то было. Время — UTC, как в log.txt.
"""
import ctypes
import re
import subprocess
import time

lib = ctypes.CDLL("/usr/lib/libproc.dylib")


def used(pid):
    """Прочитано и записано процессом, байт: rusage_info_v2, поля ri_diskio_bytesread и ri_diskio_byteswritten."""
    b = (ctypes.c_uint64 * 64)()
    if lib.proc_pid_rusage(pid, 2, ctypes.byref(b)) != 0:
        return None
    # Первые 16 байт — uuid, дальше шестнадцать полей v0 и v1, за ними два нужных.
    return b[18], b[19]


def disk():
    t = subprocess.run(["/usr/sbin/ioreg", "-c", "IOBlockStorageDriver", "-r", "-w0"], capture_output=True, text=True).stdout
    return tuple(sum(int(x) for x in re.findall(rf'"{k}"=(\d+)', t)) for k in ("Bytes (Read)".replace("(", r"\(").replace(")", r"\)"), "Bytes (Write)".replace("(", r"\(").replace(")", r"\)"), r"Total Time \(Read\)", r"Total Time \(Write\)"))


def procs():
    t = subprocess.run(["/bin/ps", "-axo", "pid=,comm="], capture_output=True, text=True).stdout
    return {int(a): c for a, c in (x.split(None, 1) for x in t.splitlines() if x.strip()) if c.endswith("/Kira") or "WebKit" in c}


was, all_was, then = {}, disk(), time.time()
while True:
    time.sleep(0.5)
    now, rows = time.time(), []
    for pid, name in procs().items():
        u = used(pid)
        if u and pid in was and u != was[pid]:
            rows.append(f"{name.rsplit('/', 1)[-1]}({pid}) чт {(u[0] - was[pid][0]) / 1e6:.2f} зап {(u[1] - was[pid][1]) / 1e6:.2f} МБ")
        if u:
            was[pid] = u
    d = disk()
    r, w, tr, tw = (a - b for a, b in zip(d, all_was))
    gap, all_was, then = now - then, d, now
    busy = (tr + tw) / 1e9 / gap * 100
    if rows or busy > 5:
        print(time.strftime("%H:%M:%S", time.gmtime(now)), f"весь диск: чт {r / 1e6:.1f} зап {w / 1e6:.1f} МБ, «занят» {busy:.0f} %;", "; ".join(rows), flush=True)
