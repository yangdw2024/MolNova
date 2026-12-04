#!/usr/bin/env python3
"""
MolNova Cross-Software Benchmark & Public Dataset Reproducer.

Measures wall-clock load time, peak RSS memory, and atom/cell parity between
MolNova headless CLI and optional locally installed VMD (`vmd` / `VMD_BIN`).
Can also download public RCSB PDB benchmark structures when `--download-public` is passed.
"""
import argparse
import json
import os
import shutil
import subprocess
import tempfile
import time
import urllib.request
from pathlib import Path

try:
    import psutil
except ImportError:
    psutil = None


PUBLIC_PDBS = {
    "1AON_GroEL_58k": "https://files.rcsb.org/download/1AON.pdb",
    "4V5D_Ribosome_140k": "https://files.rcsb.org/download/4V5D.pdb",
}


def run_with_rss(cmd):
    t0 = time.perf_counter()
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    peak_bytes = 0
    if psutil is not None:
        try:
            proc = psutil.Process(p.pid)
            while p.poll() is None:
                try:
                    mem = proc.memory_info()
                    peak_bytes = max(peak_bytes, getattr(mem, "peak_wset", mem.rss))
                except Exception:
                    pass
                time.sleep(0.015)
        except Exception:
            pass
    out, err = p.communicate()
    dt_ms = (time.perf_counter() - t0) * 1000.0
    return p.returncode, dt_ms, peak_bytes / (1024 * 1024), out.decode("utf-8", "ignore"), err.decode("utf-8", "ignore")


def main():
    ap = argparse.ArgumentParser(description="Reproduce MolNova vs VMD benchmarks.")
    ap.add_argument("--molnova", default=shutil.which("molnova") or "target/release/molnova", help="Path to molnova binary")
    ap.add_argument("--vmd", default=os.environ.get("VMD_BIN") or shutil.which("vmd"), help="Optional path to VMD binary")
    ap.add_argument("--input", action="append", default=[], help="Local PDB/GRO file(s) to benchmark")
    ap.add_argument("--download-public", action="store_true", help="Download public RCSB PDB structures to a temp dir")
    args = ap.parse_args()

    tmp = Path(tempfile.mkdtemp(prefix="molnova_bench_"))
    files = [Path(p) for p in args.input]

    if args.download_public:
        for name, url in PUBLIC_PDBS.items():
            dest = tmp / f"{name}.pdb"
            print(f"Downloading {name} from {url} ...")
            urllib.request.urlretrieve(url, dest)
            files.append(dest)

    if not files:
        print("No input files specified. Pass --input <file.pdb/gro> or --download-public.")
        return

    for path in files:
        sc = tmp / f"{path.stem}.scene.json"
        rc, ms, mb, _, _ = run_with_rss([str(args.molnova), "--open", str(path), "--scene-json", str(sc)])
        atoms = json.loads(sc.read_text(encoding="utf-8")).get("atom_count") if sc.is_file() else None
        print(f"[MolNova] {path.name}: rc={rc} time={ms:.1f} ms peak_rss={mb:.1f} MB atoms={atoms}")

        if args.vmd and Path(args.vmd).exists():
            tcl = tmp / f"{path.stem}.tcl"
            p_fwd = str(path.resolve()).replace("\\", "/")
            tcl.write_text(
                f"set m [mol new {{{p_fwd}}} waitfor all]\n"
                f'puts "VMD_ATOMS=[molinfo $m get numatoms]"\n'
                f"quit\n",
                encoding="utf-8",
            )
            rc, ms, mb, out, _ = run_with_rss([str(args.vmd), "-dispdev", "text", "-e", str(tcl)])
            vmd_atoms = next((l.split("=")[1] for l in out.splitlines() if l.startswith("VMD_ATOMS=")), "?")
            print(f"[VMD    ] {path.name}: rc={rc} time={ms:.1f} ms peak_rss={mb:.1f} MB atoms={vmd_atoms}")


if __name__ == "__main__":
    main()
