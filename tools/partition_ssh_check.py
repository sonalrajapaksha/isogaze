#!/usr/bin/env python3
import argparse
import json
from pathlib import Path
import subprocess
import time
import uuid

from linux_check import until

WORKER = """#!/usr/bin/python3
import os
from pathlib import Path
import signal
import subprocess
import sys
import threading
import time

behavior = Path("/test/behavior").read_text().strip()
binary = "/test/alternate" if behavior == "version" else "/test/isogaze"
args = [binary, *sys.argv[1:]]

def launched(pid):
    with open("/test/launches", "a") as log:
        print(pid, file=log)

if behavior == "stopped":
    child = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    os.kill(child.pid, signal.SIGSTOP)
    launched(child.pid)

    def forward():
        try:
            while data := os.read(0, 8192):
                child.stdin.write(data)
                child.stdin.flush()
        except BrokenPipeError:
            pass
        finally:
            child.stdin.close()
            Path(f"/test/input-ended-{child.pid}").touch()

    threading.Thread(target=forward, daemon=True).start()
    reply = child.stdout.read()
    status = child.wait()
    Path(f"/test/reply-bytes-{child.pid}").write_text(str(len(reply)))
    sys.stdout.buffer.write(reply)
    sys.exit(128 - status if status < 0 else status)

launched(os.getpid())
if behavior == "slow":
    time.sleep(2)
os.execv(binary, args)
"""

SERVER = """Port 22
HostKey /test/host
PidFile /test/sshd.pid
AuthorizedKeysFile /test/authorized_keys
PermitRootLogin prohibit-password
PasswordAuthentication no
UsePAM no
ClientAliveInterval 1
ClientAliveCountMax 2
"""


def docker(*args, **kwargs):
    return subprocess.run(["docker", *map(str, args)], check=True, **kwargs)


def inside(container, *args, **kwargs):
    return docker("exec", "-i", container, *args, **kwargs)


def put(container, file, data):
    inside(container, "sh", "-c", 'cat > "$1"', "sh", file, input=data)


def get(container, file):
    return inside(container, "cat", file, capture_output=True).stdout


def mesh(first, count):
    points = " ".join(f"{i} 0 0 {i + .4} 0 0 {i} 1 0" for i in range(first, first + count))
    point_ids = " ".join(str(i) for i in range(3 * first, 3 * (first + count)))
    connectivity = " ".join(str(i) for i in range(3 * count))
    offsets = " ".join(str(3 * i) for i in range(1, count + 1))
    kinds = "5 " * count
    values = " ".join(str(i % 13) for i in range(3 * first, 3 * (first + count)))
    return f"""<?xml version="1.0"?>
<VTKFile type="UnstructuredGrid" version="0.1" byte_order="LittleEndian">
<UnstructuredGrid><Piece NumberOfPoints="{3 * count}" NumberOfCells="{count}">
<PointData>
<DataArray type="UInt64" Name="global_point_id" format="ascii">{point_ids}</DataArray>
<DataArray type="Float64" Name="value" format="ascii">{values}</DataArray>
</PointData>
<Points><DataArray type="Float64" NumberOfComponents="3" format="ascii">{points}</DataArray></Points>
<Cells>
<DataArray type="UInt64" Name="connectivity" format="ascii">{connectivity}</DataArray>
<DataArray type="UInt64" Name="offsets" format="ascii">{offsets}</DataArray>
<DataArray type="UInt8" Name="types" format="ascii">{kinds}</DataArray>
</Cells></Piece></UnstructuredGrid></VTKFile>
""".encode()


def configure_worker(worker, public_key):
    inside(worker, "ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", "/test/host")
    put(worker, "/test/authorized_keys", public_key)
    put(worker, "/test/sshd.conf", SERVER.encode())
    put(worker, "/test/worker", WORKER.encode())
    put(worker, "/test/behavior", b"normal\n")
    put(worker, "/test/launches", b"")
    inside(worker, "chmod", "700", "/test/worker")
    inside(worker, "/usr/sbin/sshd", "-f", "/test/sshd.conf")
    return get(worker, "/test/host.pub").split()[:2]


def job(coordinator, partitions, label, picture=False):
    output = f"/test/{label}.vtu"
    plan = {
        "version": 1,
        "partitions": partitions,
        "statistics": [{"name": "value", "association": "point"}],
        "surface_integrals": [{"name": "value", "association": "point"}],
        "output": output,
    }
    if picture:
        plan["picture"] = {"path": f"/test/{label}.png", "width": 128, "height": 96}
    put(coordinator, f"/test/{label}.json", json.dumps(plan).encode())
    shell = 'echo "$$" > "/test/$1.pid"; exec /test/isogaze partition "/test/$1.json"'
    return subprocess.Popen(
        ["docker", "exec", "-e", "ISOGAZE_MEMORY_BUDGET_BYTES=1073741824",
         coordinator, "sh", "-c", shell, "sh", label],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    )


def finish(process, label, expected, coordinator):
    out, err = process.communicate(timeout=55)
    if expected is None:
        if process.returncode:
            raise RuntimeError(f"{label}: {err.decode()}")
        print(f"{label}: exit 0", flush=True)
        return json.loads(out)
    if not process.returncode or expected not in err.decode() or out:
        raise RuntimeError(f"{label}: exit {process.returncode}, stdout {out!r}, stderr {err!r}")
    inside(coordinator, "test", "!", "-e", f"/test/{label}.vtu")
    print(f"{label}: exit {process.returncode}, {expected}; no output published", flush=True)
    return None


def launches(worker):
    return [int(pid) for pid in get(worker, "/test/launches").split()]


def running(worker, pid):
    return exists(worker, f"/proc/{pid}/stat")


def exists(container, path):
    return subprocess.run(["docker", "exec", container, "test", "-e", path]).returncode == 0


def stopped_remote(worker, previous):
    def stopped():
        for pid in launches(worker):
            result = subprocess.run(
                ["docker", "exec", worker, "cat", f"/proc/{pid}/status"], capture_output=True,
            )
            if pid not in previous and any(
                line.startswith(b"State:") and line.split()[1] == b"T"
                for line in result.stdout.splitlines()
            ):
                return pid
        return None

    return until(stopped, "paused remote worker process was not observed", timeout=25)


def resume(worker, pid):
    if running(worker, pid):
        inside(worker, "kill", "-CONT", str(pid))


def remote(alias, path="/test/piece.vtu", hosts="known_hosts"):
    return {
        "source": path,
        "ssh": {
            "host": f"root@{alias}",
            "executable": "/test/worker",
            "command": [
                "ssh", "-T", "-i", "/test/client", "-oBatchMode=yes", "-oIdentitiesOnly=yes",
                "-oStrictHostKeyChecking=yes", f"-oUserKnownHostsFile=/test/{hosts}",
                "-oGlobalKnownHostsFile=/dev/null", "-oConnectTimeout=3",
                "-oServerAliveInterval=1", "-oServerAliveCountMax=2",
            ],
        },
    }


def scenarios(coordinator, workers, aliases, network):
    parts = [remote(alias) for alias in aliases]
    for i, worker in enumerate(workers):
        data = mesh(i * 2, 2)
        put(worker, "/test/piece.vtu", data)
        put(coordinator, f"/test/local-{i}.vtu", data)
    put(coordinator, "/test/serial.vtu", mesh(0, 6))
    serial = finish(job(coordinator, [{"source": "/test/serial.vtu"}], "serial", True), "serial", None, coordinator)
    local = finish(job(coordinator, [{"source": f"/test/local-{i}.vtu"} for i in range(3)], "local", True), "local", None, coordinator)
    distributed = finish(job(coordinator, parts, "distributed", True), "distributed", None, coordinator)
    if distributed != local or local != serial or serial["cells"] != 6:
        raise RuntimeError(f"partition comparisons differ: {serial=} {local=} {distributed=}")
    for extension in ("vtu", "png"):
        digests = [get(coordinator, f"/test/{label}.{extension}") for label in ("serial", "local", "distributed")]
        if len(set(digests)) != 1:
            raise RuntimeError(f"{extension} artifact differs across serial, local and SSH runs")
    print("serial, same-system and SSH reports, VTUs and pictures agree byte for byte", flush=True)

    worker, alias = workers[0], aliases[0]
    single = [remote(alias)]
    put(worker, "/test/behavior", b"slow\n")
    started = time.monotonic()
    slow = finish(job(coordinator, single, "slow"), "slow", None, coordinator)
    if time.monotonic() - started < 2 or slow["cells"] != 2:
        raise RuntimeError("the slow worker did not finish its original partition")

    previous = launches(worker)
    put(worker, "/test/behavior", b"stopped\n")
    process = job(coordinator, single, "killed")
    pid = stopped_remote(worker, previous)
    put(worker, "/test/behavior", b"normal\n")
    inside(worker, "kill", "-KILL", str(pid))
    finish(process, "killed", None, coordinator)
    if len(launches(worker)) != len(previous) + 2:
        raise RuntimeError("the killed worker was not restarted exactly once")

    put(worker, "/test/behavior", b"version\n")
    finish(job(coordinator, single, "version"), "version", "unsupported partition protocol version", coordinator)
    put(worker, "/test/behavior", b"normal\n")
    previous = launches(worker)
    finish(job(coordinator, [remote(alias, hosts="wrong_hosts")], "wrong-key"),
           "wrong-key", "HOST IDENTIFICATION HAS CHANGED", coordinator)
    if launches(worker) != previous:
        raise RuntimeError("the wrong host key started a remote worker")

    previous = launches(worker)
    put(worker, "/test/behavior", b"stopped\n")
    process = job(coordinator, single, "network-cut")
    pid = stopped_remote(worker, previous)
    docker("network", "disconnect", network, worker)
    try:
        finish(process, "network-cut", "failed after one restart", coordinator)
        resume(worker, pid)
        until(lambda: not running(worker, pid), "worker survived the network cut")
    finally:
        docker("network", "connect", "--alias", alias, network, worker)

    previous = launches(worker)
    process = job(coordinator, single, "cancel")
    pid = stopped_remote(worker, previous)
    coordinator_pid = get(coordinator, "/test/cancel.pid").strip().decode()
    lifeline = f"/test/input-ended-{pid}"
    if exists(worker, lifeline):
        raise RuntimeError("the coordinator closed the worker lifeline while it was still running")
    inside(coordinator, "kill", "-TERM", coordinator_pid)
    until(lambda: exists(worker, lifeline), "the remote worker did not receive EOF on cancellation")
    resume(worker, pid)
    out, _ = process.communicate(timeout=25)
    if not process.returncode or out:
        raise RuntimeError("coordinator cancellation published a result")
    until(lambda: not running(worker, pid), "worker survived coordinator cancellation")
    if get(worker, f"/test/reply-bytes-{pid}") != b"0":
        raise RuntimeError("the remote worker returned a reply after cancellation")
    inside(coordinator, "test", "!", "-e", "/test/cancel.vtu")
    print("cancel: coordinator and remote worker exited; no output published", flush=True)


def main():
    parser = argparse.ArgumentParser(description="Run SSH partition acceptance in isolated Linux containers")
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--alternate", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    run_id = f"isogaze-ssh-{uuid.uuid4().hex[:10]}"
    image = f"{run_id}:test"
    setup = f"{run_id}-setup"
    names = [f"{run_id}-{i}" for i in range(4)]
    aliases = [f"worker-{i}" for i in range(1, 4)]
    coordinator, *workers = names
    try:
        docker("run", "--name", setup, "rust:1.96", "sh", "-ec",
               "apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends openssh-server python3-minimal && mkdir -p /test /run/sshd")
        docker("commit", setup, image, stdout=subprocess.DEVNULL)
        docker("network", "create", "--internal", run_id, stdout=subprocess.DEVNULL)
        for name, alias in zip(names, ["coordinator", *aliases]):
            docker("run", "-d", "--init", "--name", name, "--hostname", alias,
                   "--network", run_id, "--network-alias", alias, image, "sleep", "infinity",
                   stdout=subprocess.DEVNULL)
            docker("cp", args.binary.resolve(), f"{name}:/test/isogaze")
        docker("cp", args.alternate.resolve(), f"{workers[0]}:/test/alternate")
        inside(coordinator, "ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", "/test/client")
        pubkey = get(coordinator, "/test/client.pub")
        key_lines = [b" ".join([alias.encode(), *configure_worker(worker, pubkey)]) for worker, alias in zip(workers, aliases)]
        put(coordinator, "/test/known_hosts", b"\n".join(key_lines) + b"\n")
        wrong = b" ".join([aliases[0].encode(), *key_lines[1].split()[1:]]) + b"\n"
        put(coordinator, "/test/wrong_hosts", wrong)
        scenarios(coordinator, workers, aliases, run_id)
        args.evidence.mkdir(parents=True, exist_ok=True)
        for label in ("serial", "local", "distributed"):
            (args.evidence / f"ssh-{label}.png").write_bytes(get(coordinator, f"/test/{label}.png"))
    finally:
        for name in [*names, setup]:
            subprocess.run(["docker", "rm", "-f", name], check=False, capture_output=True)
        subprocess.run(["docker", "network", "rm", run_id], check=False, capture_output=True)
        subprocess.run(["docker", "image", "rm", image], check=False, capture_output=True)


if __name__ == "__main__":
    main()
