#!/usr/bin/env python3
import argparse
import json
import subprocess
import sys
import time
from pathlib import Path

STUDIES = Path(__file__).resolve().parent
PROTOCOL = "2025-06-18"
POLL_SECONDS = 1
FAILED_VERDICT_EXIT = 7
DECIDED_AGAINST = 3


class Stopped(Exception):
    def __init__(self, message, code=1):
        super().__init__(message)
        self.code = code


class Tools:
    def __init__(self, isogaze, project):
        self.process = subprocess.Popen(
            [isogaze, "agent", "serve", "--project", project],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        self.sent = 0
        client = {"name": "isogaze-design-study", "version": "1"}
        self.request(
            "initialize",
            {"protocolVersion": PROTOCOL, "capabilities": {}, "clientInfo": client},
        )
        self.send({"method": "notifications/initialized"})

    def send(self, message):
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        self.process.stdin.flush()

    def request(self, method, params):
        self.sent += 1
        self.send({"id": self.sent, "method": method, "params": params})
        for line in self.process.stdout:
            reply = json.loads(line)
            if reply.get("id") == self.sent:
                if "error" in reply:
                    raise Stopped(f"{method}: {reply['error']}")
                return reply["result"]
        raise Stopped("the agent server stopped")

    def call(self, name, arguments):
        result = self.request("tools/call", {"name": name, "arguments": arguments})
        if result.get("isError"):
            raise Stopped(f"{name}: {result['structuredContent']}")
        return result["structuredContent"]["data"]

    def close(self):
        self.process.stdin.close()
        self.process.wait()


class Study:
    def __init__(self, tools, isogaze, project):
        self.tools = tools
        self.isogaze = isogaze
        self.project = project
        self.results = project.parent / "results"
        self.results.mkdir(exist_ok=True)

    def step(self, number, planned, measured):
        result = self.results / f"step-{number}.json"
        if result.exists():
            print(f"Step {number}: {result.name} exists, so it is not run again", flush=True)
            return require_pass(json.loads(result.read_text())["verification_report"])
        if planned:
            self.propose(planned, measured)
        return self.run(number, result)

    def propose(self, planned, measured):
        status = self.tools.call("proposal_status", {})
        current = {
            (parameter["document"], parameter["parameter"]): parameter["value"]
            for parameter in status["design_parameters"]
        }
        changes = [
            {**change, "old": current[change["document"], change["parameter"]]}
            for change in planned["changes"]
        ]
        if all(change["old"] == change["new"] for change in changes):
            return
        waiting = [
            entry["proposal"]["id"]
            for entry in status["proposals"]
            if entry["proposal"]["status"]["state"] in ("pending", "approved")
            and wanted(entry["proposal"]["changes"]) == wanted(changes)
        ]
        if waiting:
            identifier = waiting[0]
        else:
            rationale = planned["rationale"].format(measured=measured)
            identifier = self.tools.call(
                "proposal_submit", {"changes": changes, "rationale": rationale}
            )["id"]
        print(f"Proposal {identifier} waits for the engineer. In another terminal, run:")
        print(f'  isogaze proposal approve "{self.project}" {identifier} --engineer "<name>"')
        print(
            f'  isogaze proposal reject "{self.project}" {identifier}'
            ' --engineer "<name>" --reason "<reason>"',
            flush=True,
        )
        self.wait(identifier)

    def wait(self, identifier):
        while True:
            found = self.tools.call("proposal_status", {"proposal_id": identifier})
            status = found["proposals"][0]["proposal"]["status"]
            if status["state"] == "applied":
                print(f"{identifier} was approved by {status['decision']['engineer']}", flush=True)
                return
            if status["state"] in ("rejected", "abandoned"):
                raise Stopped(f"{identifier} is {status['state']}: {status}", DECIDED_AGAINST)
            time.sleep(POLL_SECONDS)

    def run(self, number, result):
        started = time.monotonic()
        finished = subprocess.run(
            [self.isogaze, "run", self.project, "--out", result],
            stdout=subprocess.PIPE,
            text=True,
        )
        if finished.returncode not in (0, FAILED_VERDICT_EXIT):
            raise Stopped(f"isogaze run failed with exit code {finished.returncode}")
        (self.results / f"step-{number}.run.json").write_text(finished.stdout)
        stages = json.loads(finished.stdout)["stages"]
        reran = [stage["stage"] for stage in stages if not stage["reused"]]
        print(f"Step {number}: ran {', '.join(reran)} in {time.monotonic() - started:.1f} s")
        return require_pass(self.tools.call("verify_report", {}))


def wanted(changes):
    return {(change["document"], change["parameter"]): change["new"] for change in changes}


def require_pass(report):
    checks = {check["id"]: check for check in report["checks"]}
    reference = next(check for id, check in checks.items() if id.endswith("reference-comparison"))
    evidence = {item["quantity"]: item for item in reference["evidence"]}
    if report["verdict"] != "pass":
        failed = [id for id, check in checks.items() if check["verdict"] == "fail"]
        raise Stopped(f"the report is {report['verdict']}. Failed checks: {failed}")
    measured, expected = evidence["measured"], evidence["expected"]
    error = measured["value"] / expected["value"] - 1
    shown = f"{measured['value']:.4g} {measured['unit']}"
    print(f"  report passes, measured {shown}, {error:+.3%} from the reference", flush=True)
    return shown


def main():
    parser = argparse.ArgumentParser(description="Drive a design study as an external MCP agent")
    parser.add_argument("study", choices=["cantilever", "pipe"])
    parser.add_argument("project", type=Path)
    parser.add_argument("--isogaze", default="isogaze")
    args = parser.parse_args()

    project = args.project.resolve(strict=True)
    plan = json.loads((STUDIES / args.study / "plan.json").read_text())
    tools = Tools(args.isogaze, project)
    try:
        study = Study(tools, args.isogaze, project)
        measured = None
        for number, planned in enumerate([None, *plan]):
            measured = study.step(number, planned, measured)
        print(f"The study is complete after {len(plan)} approved changes")
    except Stopped as stopped:
        print(stopped, file=sys.stderr)
        return stopped.code
    finally:
        tools.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
