# Focus Timer

A compact Faceplate Round 5 focus timer for VioletOS. It offers 25/5, 50/10, 15-minute, and adjustable custom focus sessions; an at-a-glance dot dial; pause, resume and reset; local-day session streaks; and subtle start, pause, and focus-completion haptics. It follows the phone's current Faceplate theme and city clock.

Completed focus sessions and streak state are stored in `/data/focus-timer.state.0` and `.1` using alternating revisions so a partial write leaves the previous state available.

## Build and test

Copy the repository into `apps/focus-timer` in a Violet Agent app workspace. From the workspace root, run `./build focus-timer` to produce the installable package for the paired phone. Run `cargo test -p focus-timer` from the same workspace to run the host tests.
