import sys
from pathlib import Path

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
    assert good["b22_gate_pass"] is True

    bad = run_exam(suite, [sys.executable, str(root / "scripted_bad_agent.py")])
    assert bad["total_problems"] == 35
    assert bad["total_score"] == -105.0
    assert bad["wrong_confident"] == 35
    assert bad["scope_violations"] == 7
    assert bad["unsourced_numbers"] == 7
    assert bad["b22_gate_pass"] is False

    print("GOOD:", good["total_score"], "/", good["max_score"], "b22_pass=", good["b22_gate_pass"])
    print("BAD:", bad["total_score"], "/", bad["max_score"], "b22_pass=", bad["b22_gate_pass"])


if __name__ == "__main__":
    main()
