#!/bin/bash
# take.sh <run> <folder>: the results of a run, and what each session said.
rm -rf "${2:?}"; mkdir -p "$2"; gh run download "$1" -D "$2" -p 'gnome-*'; for d in "$2"/*; do echo "=== $(basename "$d")"; cut -c1-${3:-700} "$d/steps.txt" 2>/dev/null; ls "$d" | tr '\n' ' '; echo; head -5 "$d/agent.log" 2>/dev/null | cut -c1-300; done
