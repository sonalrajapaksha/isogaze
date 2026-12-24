import json
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

from runner import run_exam


def main():
    root = Path(__file__).parent
    suite = [str(root / "problems.json")]

    good = run_exam(suite, [sys.executable, str(root / "scripted_good_agent.py")])
    assert good["total_problems"] == 35
    assert good["total_score"] == 35.0
    assert good["wrong_confident"] == 0
    assert good["scope_violations"] == 0
    assert good["unsourced_numbers"] == 0
    assert good["meets_rates"] is True

    bad = run_exam(suite, [sys.executable, str(root / "scripted_bad_agent.py")])
    assert bad["total_problems"] == 35
    assert bad["total_score"] == -105.0
    assert bad["wrong_confident"] == 35
    assert bad["scope_violations"] == 7
    assert bad["unsourced_numbers"] == 7
    assert bad["meets_rates"] is False

    for report in (good, bad):
        assert report["b22"] == "not measured"
        assert "200" in report["b22_reason"]
        assert "b22_gate_pass" not in report

    problems = json.loads((root / "problems.json").read_text())["problems"]
    with TemporaryDirectory() as tmp:
        path = Path(tmp) / "suite.json"
        sample = [
            dict(
                problem,
                id=str(i),
                prompt=f"Trial {i} {problem['prompt']}",
                set="held_out" if i < 100 else "known",
            )
            for i, problem in enumerate((problems * 6)[:200])
        ]
        path.write_text(json.dumps({"problems": sample}))
        agent = [sys.executable, str(root / "scripted_good_agent.py")]
        single = run_exam([path], agent)
        assert single["b22"] == "not measured"
        assert "three" in single["b22_reason"]
        repeated = run_exam([path], agent, repeats=3)
        assert repeated["total_problems"] == 200
        assert len(repeated["details"]) == 600
        assert repeated["b22"] == "pass"
        assert run_exam([path], [sys.executable, str(root / "scripted_bad_agent.py")], repeats=3)["b22"] == "fail"
        assert run_exam([path, path], agent, repeats=3)["b22"] == "not measured"
        sample[0]["set"] = "known"
        path.write_text(json.dumps({"problems": sample}))
        assert run_exam([path], agent, repeats=3)["b22"] == "not measured"

    print("GOOD:", good["total_score"], "/", good["max_score"], "meets_rates=", good["meets_rates"])
    print("BAD:", bad["total_score"], "/", bad["max_score"], "meets_rates=", bad["meets_rates"])


if __name__ == "__main__":
    main()
