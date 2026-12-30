"""Select molly-core integration tests for the scoped pre-push cargo test job."""
import subprocess
import sys
from pathlib import Path

root = Path("crates/molly-core/tests")
available = {p.stem for p in root.glob("*.rs")}
available |= {p.parent.name for p in root.glob("*/main.rs")}
changed = subprocess.check_output(
    ["git", "diff", "--name-only", "origin/main..HEAD", "--", "crates/molly-core"],
    text=True,
).splitlines()
# These integration tests alone take more than a minute. Hosted CI runs them,
# unless this change edits the test itself.
slow = {"real_repository", "resume_e2e", "run_loop", "run_result_contract", "seams_cli"}
direct = set()
matched = set()
for f in changed:
    parts = Path(f).parts[2:]
    if len(parts) >= 2 and parts[0] == "tests":
        name = parts[1][:-3] if len(parts) == 2 and parts[1].endswith(".rs") else (parts[1] if len(parts) > 2 else "")
        if name in available:
            direct.add(name)
    elif len(parts) >= 2 and parts[0] == "src":
        modules = []
        for i, part in enumerate(parts[1:]):
            if i == len(parts) - 2:
                if not part.endswith(".rs"):
                    continue
                part = part[:-3]
            if part not in ("main", "mod", "tests"):
                modules.append(part)
        for module in modules:
            aliases = {module}
            if module.endswith("s") and len(module) > 3:
                aliases.add(module[:-1])
            if module == "task_journal":
                aliases.add("journal")
            exact = {t for t in available if t in aliases}
            related = exact or {t for t in available if any(t.startswith(a + "_") for a in aliases)}
            matched |= related
deferred = (matched & slow) - direct
if deferred:
    print("cargo test: leaving slow molly-core integration tests to hosted CI: " + ", ".join(sorted(deferred)), file=sys.stderr)
# Keep automatic matches small; every directly changed integration test still runs.
inferred = sorted(matched - slow - direct)
if len(inferred) > 3:
    print("cargo test: leaving other matched molly-core integration tests to hosted CI: " + ", ".join(inferred[3:]), file=sys.stderr)
inferred = inferred[:3]
print(" ".join(sorted(direct | set(inferred))))
