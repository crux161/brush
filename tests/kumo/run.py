#!/usr/bin/env python3
"""Run original NS2 cases on QEMU, or stage them with nimbus-deploy for OPI5."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess


def verify(serial, status):
    """Every case must run: an expansion error can otherwise skip a check command."""
    script = Path(__file__).with_name("scripts.sh").read_text()
    expected = re.findall(r'^check ([\w-]+) ', script, re.MULTILINE)
    start = serial.find("NS2 SCRIPT SUITE START\n")
    end = serial.find("NS2 SCRIPT SUITE GREEN\n", max(start, 0))
    # Firmware has its own diagnostics (e.g. the OPI5's unused MMC device).
    # Errors inside the suite still reject a zero exit status and all markers.
    serial = serial[start:end] if start >= 0 and end > start else ""
    missing = [case for case in expected if "NS2 OK: " + case + "\n" not in serial]
    passed = (status == 0 and start >= 0 and end > start and not missing
              and "error:" not in serial and "NS2 FAIL:" not in serial and "TOWER" not in serial)
    return {"status": status, "passed": passed, "missing": missing, "cases": len(expected)}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--sdk", type=Path, required=True)
    p.add_argument("--brush", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--netboot", type=Path, help="stage an OPI5 TFTP tree instead of running QEMU")
    a = p.parse_args()
    sdk, brush, out = a.sdk.resolve(), a.brush.resolve(), a.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    # Builds may replace target/release/brush while a board is running. Stage and
    # hash this immutable snapshot, so the receipt always identifies the executed ELF.
    snapshot = out / "brush.elf"
    shutil.copy2(brush, snapshot)
    brush = snapshot
    sdk_source = json.loads((sdk / "NIMBUS-SDK.json").read_text())["source"]
    here = Path(__file__).resolve().parent
    fixture = out / "probe.elf"
    with (out / "fixture-build.log").open("w") as log:
        subprocess.run([str(sdk / "bin/nimbus-cc"), str(here / "fixture.c"), "-o", str(fixture)],
                       stdout=log, stderr=subprocess.STDOUT, check=True)
    command = [str(sdk / ("bin/nimbus-deploy" if a.netboot else "bin/nimbus-run"))]
    command += (["--board", "opi5", "--netboot", str(a.netboot.resolve())]
                if a.netboot else ["--timeout", "240"])
    command += ["--fs", "--file", str(fixture) + ":/bin/probe",
                "--file", str(fixture) + ":/work/probe",
                "--file", str(here / "scripts.sh") + ":/work/scripts.sh", str(brush),
                "--", "--noprofile", "--norc", "/work/scripts.sh"]
    with (out / "stage.log" if a.netboot else out / "serial.log").open("w") as log:
        run = subprocess.run(command, stdout=log, stderr=subprocess.STDOUT)
    result = {"command": command, "brush_sha256": hashlib.sha256(brush.read_bytes()).hexdigest(),
              "sdk_source": sdk_source}
    if a.netboot:
        assert run.returncode == 0, run.returncode
        result.update({"state": "staged", "passed": None})
    else:
        result.update(verify((out / "serial.log").read_text(), run.returncode))
    (out / "result.json").write_text(json.dumps(result, indent=2) + "\n")
    if a.netboot:
        print("NS2 suite staged for OPI5; runtime verification pending")
    else:
        assert result["passed"], result
        print("NS2 SCRIPT SUITE GREEN")


if __name__ == "__main__":
    main()
