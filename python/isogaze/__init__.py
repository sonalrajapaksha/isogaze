import json
import os
from pathlib import Path
import queue
import shutil
import subprocess
import tempfile
import threading


class IsogazeError(RuntimeError):
    pass


class Session:
    def __init__(self, executable="isogaze"):
        self._lock = threading.RLock()
        self._executable = shutil.which(executable) or os.fspath(executable)
        self._executable = os.path.abspath(self._executable)
        self._process = subprocess.Popen(
            [self._executable, "script"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            start_new_session=os.name == "posix",
        )
        self._replies = queue.SimpleQueue()
        self._reader = threading.Thread(target=self._read_replies, daemon=True)
        self._reader.start()
        self._id = 0
        self._active = None
        self._generation = None
        try:
            self._request("hello")
        except BaseException:
            self.close()
            raise

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()

    def close(self):
        with self._lock:
            if self._process.stdin.closed:
                return
            self._process.stdin.close()
            try:
                self._process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self._process.kill()
                self._process.wait()
            finally:
                self._reader.join(timeout=2)
                if not self._reader.is_alive():
                    self._process.stdout.close()

    def _read_replies(self):
        try:
            for line in self._process.stdout:
                self._replies.put(line)
        except (OSError, ValueError):
            pass
        self._replies.put("")

    def _send(self, message):
        try:
            self._process.stdin.write(json.dumps(message, allow_nan=False) + "\n")
            self._process.stdin.flush()
        except OSError as error:
            raise IsogazeError("the Isogaze process closed the connection") from error
        except KeyboardInterrupt:
            self._process.kill()
            raise

    def _receive(self):
        while True:
            response = self._replies.get()
            if not response:
                self._replies.put("")
                raise IsogazeError("the Isogaze process ended without a response")
            result = json.loads(response)
            answered = result.get("id")
            if isinstance(answered, int) and answered < self._id:
                continue
            if result.get("version") != 1 or answered not in (None, self._id):
                raise IsogazeError("unexpected response from Isogaze")
            return result

    def _request(self, op, **payload):
        with self._lock:
            if self._process.stdin.closed:
                raise IsogazeError("session is closed")
            self._id += 1
            message = {"version": 1, "id": self._id, "op": op, **payload}
            self._send(message)
            result = self._receive()
            if "error" in result:
                raise IsogazeError(result["error"])
            return result["result"]

    def filter_schema(self):
        return self._request("filter_schema")

    def open(self, path, *, frame=0):
        with self._lock:
            previous = self._generation, self._active
            self._generation = self._active = None
            try:
                result = self._request("open", path=os.fspath(path), frame=frame)
            except IsogazeError:
                self._generation, self._active = previous
                raise
            self._generation = result["generation"]
            self._active = None
            return Chain(self, self._generation, ())

    def run_project(self, path, *, solver=False):
        return self._request("run_project", path=os.fspath(path), solver=solver)

    def export_slice_csv(self, project, destination, *, slice_node=None, overwrite=False):
        command = [
            self._executable, "export", os.fspath(project), "--slice-csv", os.fspath(destination),
        ]
        if slice_node is not None:
            command.extend(["--slice-node", str(slice_node)])
        if overwrite:
            command.append("--overwrite")
        result = subprocess.run(command, capture_output=True, text=True, encoding="utf-8")
        if result.returncode:
            raise IsogazeError(result.stderr.strip())
        return json.loads(result.stdout)

    def read_report(self, path):
        return self._request("read_report", path=os.fspath(path))

    def _select(self, chain):
        if chain._generation != self._generation:
            raise IsogazeError("this chain belongs to an earlier source")
        if chain._filters and self._active != chain._filters:
            self._active = None
            self._request("apply", generation=chain._generation, filters=chain._filters)
            self._active = chain._filters
        return chain._filters[-1]["id"] if chain._filters else 1


class Chain:
    def __init__(self, session, generation, filters):
        self._session = session
        self._generation = generation
        self._filters = filters

    def filter(self, kind, **parameters):
        previous = self._filters[-1]["id"] if self._filters else 1
        values = json.loads(json.dumps(parameters, allow_nan=False))
        if {"id", "input", "kind"} & values.keys():
            raise ValueError("id, input and kind are reserved")
        node = {"id": 7 + len(self._filters), "input": previous, "kind": kind, **values}
        return Chain(self._session, self._generation, (*self._filters, node))

    def describe(self):
        with self._session._lock:
            node = self._session._select(self)
            return self._session._request("describe", node=node)

    def array(self, name, *, association=None):
        with self._session._lock:
            node = self._session._select(self)
            values = []
            offset = 0
            while True:
                page = self._session._request(
                    "array", node=node, array=name, association=association, offset=offset
                )
                values.extend(page["values"])
                if page["end"] == page["length"]:
                    break
                offset = page["end"]
        components = page["components"]
        try:
            import numpy as np
        except ImportError:
            if components == 1:
                return values
            return [values[i:i + components] for i in range(0, len(values), components)]
        result = np.asarray(values, dtype=page["dtype"].lower())
        return result if components == 1 else result.reshape(-1, components)

    def save_data(self, path):
        with self._session._lock:
            node = self._session._select(self)
            return self._session._request("save_data", node=node, path=os.fspath(path))

    def save_picture(self, path, *, width=1920, height=1080, background="light"):
        with self._session._lock:
            node = self._session._select(self)
            return self._session._request(
                "save_picture", node=node, path=os.fspath(path), width=width, height=height,
                background=background,
            )

    def save_movie(
        self, path, *, velocity=None, width=1920, height=1080,
        fps=None, frames=None, background="light", color_map=None,
    ):
        with tempfile.TemporaryDirectory(prefix="isogaze-movie-") as directory:
            source = Path(directory) / "scene.vtu"
            self.save_data(source)
            command = [
                self._session._executable, "movie", os.fspath(source), "--out", os.fspath(path),
                "--size", f"{width}x{height}", "--background", background,
            ]
            command.extend(["--orbit"] if velocity is None else ["--particles", velocity])
            for flag, value in [("--fps", fps), ("--frames", frames), ("--color-map", color_map)]:
                if value is not None:
                    command.extend([flag, str(value)])
            result = subprocess.run(command, capture_output=True, text=True, encoding="utf-8")
            if result.returncode:
                raise IsogazeError(result.stderr.strip())
            return json.loads(result.stdout)


def replay_macro(session, macro):
    if macro.get("version") != 1:
        raise IsogazeError("unsupported macro version")
    result = []
    for step in macro["steps"]:
        session.open(step["source"], frame=step.get("frame", 0))
        result.append(session._request("apply", generation=session._generation, filters=step["filters"]))
    return result
