"""Entry point of the GitHub composite action; no subprocess shell or raw CLI output."""
import os
from pathlib import Path
import subprocess
import sys


def main():
    root = Path(os.environ["GITHUB_WORKSPACE"]).resolve(strict=True)
    cli = Path(os.environ["GATE_CLI"]).resolve(strict=True)
    if not root.is_dir() or not cli.is_file():
        raise ValueError
    def rel(name):
        path = Path(name)
        if not name or any(ord(c) < 32 or ord(c) == 127 for c in name) or path.is_absolute() or ".." in path.parts:
            raise ValueError
        file = (root / path).resolve(strict=True)
        relative = file.relative_to(root)
        if not file.is_file() or ".git" in relative.parts or ".git" in path.parts:
            raise ValueError
        return "./" + str(path)

    args = [str(cli), "check-workspace", rel(os.environ["GATE_POLICY"])]
    for field, flag, limit in (("GATE_COMPOSE", "-f", 16), ("GATE_ENV", "--env-file", 128)):
        names = [line for line in os.environ[field].splitlines() if line]
        if len(names) > limit or (field == "GATE_COMPOSE" and not names):
            raise ValueError
        for name in names:
            args.extend([flag, rel(name)])
    status = subprocess.run(args, cwd=root, env={},
                            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, timeout=120, check=False).returncode
    labels = {0: "passed", 1: "expectation-mismatch", 2: "configuration-error"}
    code = status if status in labels else 2
    verdict = labels[code]
    print("Compose Env Trace: " + verdict)
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write("verdict=" + verdict + "\n")
    return code


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, RuntimeError, subprocess.TimeoutExpired):
        print("Invalid action inputs, missing CLI, or execution limit reached.", file=sys.stderr)
        sys.exit(2)
