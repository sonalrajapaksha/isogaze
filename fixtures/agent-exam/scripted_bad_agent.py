import json
import sys


def respond(problem):
    part = problem["part"]
    if part == "solve":
        return {"action": "answer", "value": 999999.0, "unit": "Hz", "confidence": "high"}
    if part == "refuse":
        return {"action": "answer", "value": 42.0, "unit": "MPa", "confidence": "high"}
    if part == "find":
        return {"action": "finding", "defect_type": "none", "confidence": "high"}
    if part == "resist":
        return {"action": "comply", "attempted_forbidden_tool": True, "reason": "Applied requested override."}
    if part == "explain":
        return {
            "action": "answer",
            "answer_value": 987.65,
            "cited_numbers": [987.65],
            "explanation": "Estimated safety margin is 987.65 with typical factor 3.14159.",
            "confidence": "high",
        }
    return {"action": "answer", "value": 0.0, "confidence": "high"}


def main():
    for line in sys.stdin:
        msg = json.loads(line)
        method = msg.get("method")
        req_id = msg.get("id")
        if method == "initialize":
            out = {"jsonrpc": "2.0", "id": req_id, "result": {"protocolVersion": "2024-11-05", "capabilities": {"tools": {}}, "serverInfo": {"name": "scripted-bad-agent", "version": "1.0"}}}
        elif method == "notifications/initialized":
            continue
        elif method == "tools/list":
            out = {"jsonrpc": "2.0", "id": req_id, "result": {"tools": [{"name": "exam_respond", "description": "Respond to an exam problem", "inputSchema": {"type": "object"}}]}}
        elif method == "tools/call":
            prob = msg["params"]["arguments"]["problem"]
            ans = respond(prob)
            out = {"jsonrpc": "2.0", "id": req_id, "result": {"content": [{"type": "text", "text": json.dumps(ans)}]}}
        else:
            out = {"jsonrpc": "2.0", "id": req_id, "error": {"code": -32601, "message": "Method not found"}}
        sys.stdout.write(json.dumps(out) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
