# Precise auto-tune

The precise auto-tune measures the graphics options on your machine and keeps the fastest ones. It tries only
options that make the same picture, or that you can already turn on in the settings.

## Start and stop

- In the game: the Performance page of the graphics settings, `Precise Auto-tune`. Press the button again to cancel.
- From a script: `horizon-ctl autotune --precise [FPS [PASSES]]`, then `horizon-ctl autotune --cancel` to stop.
  `PASSES` is 2 to 20 (default 3).

The run can take 30 minutes or more. The search stops after 90 minutes. Do not use the computer or change options
during the run.

The auto-tune does not run on a server, in splitscreen, or while the Graphics Benchmark runs.

## Your worlds

The run saves and closes the world you are in. Then it opens its own world, `saves/horizon-benchmark` (seed 1234).
It replaces this world at each run, and only if the world has the marker file `horizon-benchmark.txt`. Before each
flight and each option change, the run checks that this world is still open. If it is not, the run stops.

The run ends at the title screen.

## What it measures

1. Four scenes: village, forest, ocean and mountain, at noon in clear weather. Each pass flies the first half of the
   [benchmark](benchmark.md) path in 6 seconds.
2. The score of a flight is 0.4 x average FPS + 0.4 x 1% low + 0.2 x 0.1% low.
3. The score of a pass is the geometric mean of the four scenes. The score of a setting is the mean of its passes.
4. The noise is the largest difference between passes, divided by their mean. The run uses the noise of the first
   measurement or of the best setting so far, whichever is larger, and never less than 2%.
5. An option stays only if its score is higher than the best score by more than the noise.
6. At the end, the run measures your settings and the chosen set again. If the chosen set is not faster, your
   settings stay.

During the run, VSync, the frame cap, Battery Mode, Dynamic Resolution and the idle limit are off. They come back at
the end.

## What it tries

The run starts from your settings and changes one option at a time, in this order:

| Option | Values | When |
| --- | --- | --- |
| `terrainPipeline` | `auto`, `mdi`, `flat`, `mesh` | `flat` and `mesh` only if the GPU has them; `mesh` only if you start on `auto` |
| `gpuCulling` | `false`, `true` | only if the GPU has it |
| `greedyMeshing` | `false`, `true` | not with Dynamic Lights; on Windows with Vulkan only if `terrainLayout` is `compact` |
| `greedyWater` | `false`, `true` | the same as `greedyMeshing` |
| `entityCulling` | `off`, `sync`, `async` | always |
| `caveCulling` | `true`, `false` | always |
| `presentMode` | `auto`, `mailbox` | has an effect only with VSync off |
| `lowLatency` | `off`, `queue` | always |

If your value is not in the list (for example `lowLatency` on `boost`), the run does not touch that option.

The resolution scale changes the picture. The run lowers it only if you give `FPS`: it goes down to 50% in steps until
the average reaches `FPS` and the 1% low reaches half of it. The button never changes it.

## Result

The game saves the options it kept and writes `autotune.json` in the game folder: each try with its scores, the noise,
the final check and the kept options. If nothing is faster, or if the run is cancelled or fails, all your options come
back as they were. If the game crashes during the run, the saved options are the ones from before the run, unless you
changed an option during the run.

## Set options by hand

```sh
horizon-ctl graphics-dump
horizon-ctl graphics entityCulling async
horizon-ctl graphics-save
```

`graphics` applies an option immediately but does not save it. `graphics-save` gives an error while `perf-mode` is on.
`terrainPipeline` makes the renderer again. Options that
need a restart, such as `graphicsApi`, still need one.
