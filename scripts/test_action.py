"""Smoke the action's gate entry point against disposable synthetic repositories."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CLI = str(Path(sys.argv[1]).resolve(strict=True))

def check(work, temp, code, verdict, **inputs):
    out = temp / "output"
    out.write_text("")
    env = dict(os.environ, GITHUB_WORKSPACE=str(work), GITHUB_OUTPUT=str(out), GATE_CLI=CLI, **inputs)
    result = subprocess.run([sys.executable, "-I", str(ROOT / "scripts/action_gate.py")], env=env,
                            cwd=work, capture_output=True, text=True, check=False)
    assert result.returncode == code, (result.returncode, result.stdout, result.stderr)
    assert out.read_text() == "verdict=" + verdict + "\n", out.read_text()
    assert result.stdout.strip().endswith(": " + verdict) and not result.stderr, result
    assert "private-value" not in result.stdout + result.stderr

with tempfile.TemporaryDirectory() as name:
    temp = Path(name)
    work = temp / "checkout"
    work.mkdir()
    (work / "base file.yaml").write_text("services:\n  web:\n    env_file: service.env\n")
    (work / "override.yaml").write_text("services:\n  web:\n    environment:\n      DB_HOST: ${DB_HOST}\n")
    (work / "service.env").write_text("DB_HOST=private-value\n")
    (work / "project.env").write_text("DB_HOST=private-value\n")
    (work / "policy.json").write_text('{"schema_version":1,"checks":[{"service":"web","key":"DB_HOST","expect":"nonempty"}]}')
    cfg = dict(GATE_POLICY="policy.json", GATE_COMPOSE="base file.yaml\noverride.yaml", GATE_ENV="project.env", DB_HOST="not-an-input")
    check(work, temp, 0, "passed", **cfg)
    cfg["GATE_ENV"] = ""
    check(work, temp, 1, "expectation-mismatch", **cfg)
    cfg["GATE_COMPOSE"] = "base file.yaml"
    check(work, temp, 0, "passed", **cfg)
    # A manifest cannot opt a neighbouring file into CI.
    (temp / "outside.env").write_text("DB_HOST=private-value\n")
    (work / "outside-link.env").symlink_to(temp / "outside.env")
    for target in ("../outside.env", "outside-link.env"):
        (work / "base file.yaml").write_text(f"services:\n  web:\n    env_file: {target}\n")
        check(work, temp, 2, "configuration-error", **cfg)
    (work / "policy.json").write_text("not a policy")
    check(work, temp, 2, "configuration-error", **cfg)
print("6 synthetic Compose action cases passed")
