# 1. Two processes that talk in JSON lines

12 December 2026

**The problem.** The part that draws has to run all day. The settings window is open for a minute at a time, and a UI framework keeps its memory for as long as the process lives.

**The decision.** Two programs. The agent is Rust, always runs and owns the settings. Home is SwiftUI on the Mac and WebView2 on Windows, and quits when you close it. They exchange one JSON object per line over a Unix socket or a named pipe.

- After every change the agent sends its whole state, so Home never has to work out what changed.
- Commands set values. None of them toggles.
- A line can be 64 KiB at most. A bad line gets an error back and the connection stays open.

**What we didn't do.** A foreign function interface between Rust and Swift. It would have put both languages in one process, which is what we wanted to avoid, and every new setting would have needed a binding.

**The cost.** The message types exist twice, once in Rust and once in Swift. `crates/effects-core/protocol.jsonl` has an example of every line, and both sides have to read that file in their tests.
