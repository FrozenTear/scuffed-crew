# Tracker debug logging

The tracker logs through `RUST_LOG`. With it unset, the daemon uses this filter:

```text
scuffed_stat_tracker=info,stat_tracker=info,surrealdb=warn
```

A filter you set replaces that default, so keep its parts in your own filter. A
directive names a log target and a level. The most specific matching target wins,
so `stat_tracker::detect::match_start=debug` turns on that module's debug lines
while `stat_tracker=info` keeps the rest of the library at info.

## Log targets

- `scuffed_stat_tracker`: the daemon. Most daemon lines name this target on purpose,
  wherever they sit in the code (the pre-game and post-game saves, the focus gate,
  the poll loop).
- `stat_tracker::<module>`: the library. A line with no `target:` logs under its
  module path, for example `stat_tracker::detect::match_start` for the pre-game
  phase detector. `scuffed_stat_tracker=debug` does not show these.
- `stat_tracker_core::<module>`: config, parse, setup and the other modules of
  `stat-tracker-core`.

## Pre-game tuning recipe

To tune the pre-game checks (map vote, hero ban, hero select, loading, roster and
ban results), turn on the daemon's debug lines and the phase detector's:

```text
RUST_LOG=scuffed_stat_tracker=debug,stat_tracker=info,stat_tracker::detect::match_start=debug,surrealdb=warn
```

`scuffed_stat_tracker=debug` alone shows the pre-game saves' own lines but not the
phase detector's, which log under `stat_tracker::detect::match_start`.

Two of these debug lines repeat on most poll ticks:

- `phase gates fail` (`stat_tracker::detect::match_start`): every poll tick whose
  frame is not a pre-game screen, such as the menus and the match itself.
- `pre-game frame turned down` (`scuffed_stat_tracker`): every tick where a
  pre-game check ran on the frame and none took it, such as a menu tick.

At the 1.5 s poll of `reader = "new"` that is about 2,400 lines an hour each (about
900 an hour at the 4 s poll of `ocr-v1`). Turn the filter back to the default when
the run is done.

## Where to set it

- Tracker run by systemd: add a drop-in with `systemctl --user edit
  scuffed-stat-tracker`, holding:

  ```ini
  [Service]
  Environment=RUST_LOG=scuffed_stat_tracker=debug,stat_tracker=info,stat_tracker::detect::match_start=debug,surrealdb=warn
  ```

  Then `systemctl --user restart scuffed-stat-tracker`. The lines go to the journal:
  `journalctl --user -u scuffed-stat-tracker`. Remove the drop-in and restart to go
  back to the default.
- Tracker started by the desktop app with no systemd unit installed: the app passes
  its own `RUST_LOG` on to the tracker it starts, and uses the default filter when
  it has none. Start the app with `RUST_LOG` set; a tracker it starts from then on
  uses it. The output is appended to `<data_dir>/daemon.log`, so that file grows by
  the volume above while the filter is on. With the unit installed (the installer
  and the package both add it), the app starts the tracker through systemd and the
  app's `RUST_LOG` has no effect: use the drop-in above.
- Tracker run by hand: set the variable for that one command, for example in bash:
  `RUST_LOG='scuffed_stat_tracker=debug,stat_tracker=info,stat_tracker::detect::match_start=debug,surrealdb=warn' scuffed-stat-tracker`.
