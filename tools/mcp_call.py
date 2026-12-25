#!/usr/bin/env python3
import argparse
import base64
import json
import subprocess
import sys
import time
from pathlib import Path

CLIENT = {"name": "isogaze-mcp-call", "version": "1"}


class Session:
    def __init__(self, isogaze, project):
        self.server = subprocess.Popen(
            [isogaze, "agent", "serve", "--project", project],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            encoding="utf-8",
        )
        self.number = 0
        self.ask(
            "initialize",
            {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": CLIENT},
        )
        self.send({"method": "notifications/initialized"})

    def send(self, message):
        self.server.stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        self.server.stdin.flush()

    def ask(self, method, params):
        self.number += 1
        self.send({"id": self.number, "method": method, "params": params})
        for line in self.server.stdout:
            answer = json.loads(line)
            if answer.get("id") == self.number:
                if "error" in answer:
                    raise SystemExit(json.dumps(answer["error"], indent=1))
                return answer["result"]
        raise SystemExit("the server closed the connection")

    def call(self, tool, arguments):
        return self.ask("tools/call", {"name": tool, "arguments": arguments})

    def finished(self, tool, arguments):
        answer = self.call(tool, arguments)
        content = answer["structuredContent"]
        job = content.get("data", {}).get("job_id") if not answer.get("isError") else None
        while job is not None:
            time.sleep(1)
            answer = self.call("job_status", {"job_id": job})
            content = answer["structuredContent"]
            if content["complete"]:
                break
        return answer

    def close(self):
        self.server.stdin.close()
        self.server.wait(timeout=30)


def main():
    parser = argparse.ArgumentParser(description="Call one Isogaze MCP tool and wait for its answer")
    parser.add_argument("project", type=Path)
    parser.add_argument("tool")
    parser.add_argument("arguments", help="JSON text, or - to read it from standard input")
    parser.add_argument(
        "--isogaze",
        default="target/debug/isogaze.exe" if sys.platform == "win32" else "target/debug/isogaze",
    )
    parser.add_argument("--picture", type=Path, help="where to keep the picture of the answer")
    parser.add_argument("--record", type=Path, help="a file that gets one line for each call")
    args = parser.parse_args()
    text = sys.stdin.read() if args.arguments == "-" else args.arguments
    arguments = json.loads(text)
    session = Session(args.isogaze, str(args.project))
    try:
        answer = session.finished(args.tool, arguments)
    finally:
        session.close()
    for part in answer["content"]:
        if part["type"] == "image" and args.picture:
            args.picture.write_bytes(base64.b64decode(part["data"]))
    content = answer["structuredContent"]
    if args.record:
        with args.record.open("a", encoding="utf-8", newline="\n") as record:
            line = {"tool": args.tool, "arguments": arguments, "answer": content}
            record.write(json.dumps(line) + "\n")
    print(json.dumps(content.get("data", content), indent=1))
    return 1 if answer.get("isError") else 0


if __name__ == "__main__":
    raise SystemExit(main())
