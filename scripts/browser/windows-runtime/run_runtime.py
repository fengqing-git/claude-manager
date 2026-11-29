#!/usr/bin/env python3
"""Run an owned native console diagnostic through a new limited interactive task."""

import argparse
import uuid

from deploy import HERE, load_run, quote, remote


def run(run_id, prerequisites):
    local, state = load_run(run_id)
    substitutions = {
        "__ROOT__": quote(state["root"]), "__RUN__": quote(run_id),
        "__MODE__": quote("prerequisites" if prerequisites else "browser"),
        "__SECONDS__": "120" if prerequisites else "930",
    }
    template = (HERE / "runtime_commands.txt").read_text()
    for token, value in substitutions.items():
        if template.count(token) != 1:
            raise RuntimeError("Runtime controller template differs")
        template = template.replace(token, value)
    remote(template, local / ("runtime-output-" + uuid.uuid4().hex + ".json"),
           timeout=150 if prerequisites else 960)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    choice = parser.add_mutually_exclusive_group(required=True)
    choice.add_argument("--prerequisites", action="store_true")
    choice.add_argument("--acknowledge-core-diagnostic-only", action="store_true")
    args = parser.parse_args()
    run(args.run_id, args.prerequisites)
