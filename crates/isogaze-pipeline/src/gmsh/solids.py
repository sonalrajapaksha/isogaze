import os
import shutil
import signal

GMSH_SHARE = 0.4
LEAST_SHARE_S = 2.0
FAILED = 1


def processor_time():
    with open("/sys/fs/cgroup/cpu.stat") as usage:
        return int(usage.readline().split()[1]) / 1e6


clock = processor_time if sys.argv[4] == "processor" else time.monotonic


def clean_work(folder):
    path = f"/work/{folder}"
    if os.path.exists(path):
        shutil.rmtree(path)
    os.makedirs(path)


def attempt(work, folder, seconds, most):
    clean_work(folder)
    sys.stdout.flush()
    child = os.fork()
    if child == 0:
        os.setpgid(0, 0)
        os.chdir(f"/work/{folder}")
        status = FAILED
        try:
            work(f"/input/{folder}", f"/work/{folder}")
            status = 0
        except SystemExit as error:
            status = error.code or 0
        except BaseException as error:
            print(f"\n*ERROR {type(error).__name__}: {error}")
        finally:
            sys.stdout.flush()
            os._exit(status)
    try:
        os.setpgid(child, child)
    except OSError:
        pass
    started = clock()
    pause = 0.002
    while True:
        done, status = os.waitpid(child, os.WNOHANG)
        if done:
            return os.waitstatus_to_exitcode(status)
        has_mesh = os.path.exists(f"/work/{folder}/{FIRST_MESH}")
        if clock() - started > (most if has_mesh else seconds):
            os.killpg(child, signal.SIGKILL)
            os.waitpid(child, 0)
            return None
        time.sleep(pause)
        pause = min(2 * pause, 0.05)


def mesh_plainly(input, work):
    os.environ[PLAIN] = "1"
    mesh_in(input, work)


def mesh_every_solid(count, seconds, digest):
    until = clock() + seconds
    for folder in range(count):
        print(f"\nisogaze_solid {folder}", flush=True)
        os.makedirs(f"/work/{folder}", exist_ok=True)
        routes = [("gmsh", mesh_in), ("gmsh_plain", mesh_plainly)]
        if digest != "none":
            routes.append(("envelope", lambda input, work: mesh_in_envelope(input, work, digest)))
        status = 0
        for index, (name, work) in enumerate(routes):
            if name == "gmsh_plain" and status not in (FAILED, INVALID_REQUEST):
                continue
            left = until - clock()
            share = max(GMSH_SHARE * left, LEAST_SHARE_S) if index + 1 < len(routes) else left
            if left <= 0:
                print("\n*ERROR no time was left for this solid", flush=True)
                break
            status = attempt(work, folder, share, left)
            print(f"\nisogaze_route {name} {status}", flush=True)
            if status == 0:
                break


mesh_every_solid(int(sys.argv[1]), float(sys.argv[2]), sys.argv[3])
