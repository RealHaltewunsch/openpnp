![OpenPNP Logo](https://raw.githubusercontent.com/openpnp/openpnp-logo/develop/logo_small.png)

# OpenPnP

Open Source SMT Pick and Place Hardware and Software

## Introduction

OpenPnP is a project to create the plans, prototype and software for a completely Open Source SMT
pick and place machine that anyone can afford. I believe that with the ubiquity of cheap, precise
motion control hardware, some ingenuity and plenty of Open Source software it should be possible
to build and own a fully functional SMT pick and place machine for under $1000.

## Project Status

OpenPnP is stable and in wide use. It is still under heavy development and new features are added continuously. See the [Downloads](http://openpnp.org/downloads) page to get started.

If you would like to keep up with our progress you can
[Watch this project on GitHub](http://github.com/openpnp/openpnp), check out
[our Twitter](http://twitter.com/openpnp), [join the discussion group](http://groups.google.com/group/openpnp),
or come chat with us on [Discord](https://discord.gg/EmsrFVx).

## Rust port

The Rust desktop application and CLI are packaged for Windows x64 as an MSI.
The **Windows Rust installer** workflow builds the package. Run the workflow
manually to install a baseline MSI, upgrade to the current build, check that
the installed CLI can read the existing job, and verify data retention after
uninstall. The release workflow attaches the Windows MSI to the published
release. [Build and verify the Windows installer](packaging/windows/README.md)

For `simulate`, `preview`, and `check-config`, `--config` selects a machine
configuration. Otherwise OpenPnP uses `OPENPNP_CONFIG_DIR` and then the existing
`~/.openpnp2` directory. The desktop uses the same default and lets you
choose a configuration in the **Machine** menu. On a new installation,
`openpnp init-config --config path/to/new-config` creates a starter offline
machine. It requires a new directory. Keep jobs and machine configuration
outside the installed application directory so they are retained across upgrades.

The Rust command-line application reads OpenPnP job, board and panel files. It
lists pending placements and exports their nominal machine coordinates in
millimeters and degrees.

```sh
cargo build --locked
cargo run --locked -- inspect samples/pnp-test/pnp-test-panelized.job.xml
cargo run --locked -- plan samples/pnp-test/pnp-test-panelized.job.xml --format csv
cargo test --locked
```

Use `plan --format json` for JSON or add `--all` to include entries marked
disabled or already placed. The output uses saved board and panel locations.

Export a fiducial CSV and replace the nominal positions with measurements in
machine millimeters. Supply at least two measured fiducials per board or panel
you want to align.

```sh
cargo run --locked -- fiducials samples/EAT001/EAT001.job.xml > measurements.csv
cargo run --locked -- plan samples/EAT001/EAT001.job.xml --measurements measurements.csv
```

Two points determine translation, rotation and uniform scale. Three or more
noncollinear points allow an affine fit. Where both a board and its parent
panel have measurements, the board uses its own fit.

`measure-fiducial` finds an isolated round pad in a prepared image from a
calibrated downward-facing camera. Provide the actual camera XY position at
exposure, the pad diameter and the search radius around the nominal mark.
Each call writes a CSV header and one measurement. Combine the rows under one
header to align a job.
In the desktop camera window, enter the exposure coordinates under
**Measure job fiducials**, then use **Find circular fiducial** to propose the
center. Review the marked pixel before recording its coordinates.

```sh
openpnp measure-fiducial path/to/job.xml frame.png --machine path/to/machine.xml \
  --camera TOP --holder Brd1 --fiducial FID1 --camera-x-mm 145.55 \
  --camera-y-mm 33.76 --diameter-mm 1 --search-radius-mm 1.5
```

For live setup, `controller-measure-fiducial` approaches the nominal mark at
Safe Z and uses the reported position at capture. This requires a fixed
downward camera sharing the direct X/Y axes with the nozzles.

```sh
openpnp controller-measure-fiducial path/to/job.xml --machine path/to/machine.xml \
  --driver DRIVER_ID --camera TOP --device 0 --holder Brd1 --fiducial FID1 \
  --diameter-mm 1 --search-radius-mm 1.5 --feed-mm-per-min 120 --confirm-prepared
```

Omit `--fiducial` to measure all active marks on a holder in one controller
session, and repeat `--holder` for additional boards or panels. The command
writes the CSV after all selected measurements pass the alignment fit.

Run a job offline against a matching OpenPnP configuration:

```sh
cargo run --locked -- simulate \
  src/test/resources/config/JobProcessorTest/pnp-test-panelized.job.xml \
  --config src/test/resources/config/JobProcessorTest
```

The simulator reads `parts.xml`, `packages.xml` and `machine.xml`. It selects
an enabled feeder, a nozzle on the default head, and a compatible tip, then
writes the logical feed, pick and place sequence as JSON. It uses saved
nominal placements by default and assumes every simulated pick succeeds.
Pass `--measurements measurements.csv` to `simulate` or `preview` to apply
measured fiducial alignment before calculating placement positions and motion.
Feeder pick positions still come from the machine configuration. Fixed feeders
provide their saved pick coordinates. Strip and tray feeders advance their
pocket counters in memory, and the simulator selects the next enabled feeder
when a tray or strip reaches its configured capacity.

Add `--motion` to a simulation with configured nozzle axes and Safe Z zones
to preview approach, contact, and retract waypoints in controller coordinates.
Supply `--gcode-feed-mm-per-min 600` to include G-code for those waypoints.
The trace is an offline preview of saved positions and part heights.
For `MinimalRotation`, the first pick starts from the configured rotary home
coordinate. Each subsequent pick uses the last planned position of its rotary
axis. Live execution reads the controller angle again after feeding and uses
the measured angle to prepare the pick and place.

To inspect every step and its ordered events in one JSON report, use a job
and configuration with calibrated part heights and modeled pick positions.

```sh
cargo run --locked -- preview path/to/example.job.xml \
  --config path/to/config --gcode-feed-mm-per-min 600 > preview.json
```

The report contains zero-based `operation_index` values and `events` arrays.
Motion events include nozzle poses, controller axes and driver commands.
Logical-only operations have empty event arrays. Add `--vacuum` or
`--auto-feed` for the mock outputs described below. An unsupported requested
mapping fails preflight before JSON output. The command opens no controller
connection. `source_simulated` identifies jobs marked by the desktop exporter.

To inspect a requested nozzle position in controller coordinates, use the saved
`machine.xml`. The conversion handles controller axes, virtual axes, mapped
axes, affine transforms, static head offsets and configured soft limits.

```sh
cargo run --locked -- axes src/test/resources/config/SampleJobTest/machine.xml \
  --nozzle N1 --x-mm 150 --y-mm 60 --z-mm -10 --rotation-deg 25
```

Add `--gcode-feed-mm-per-min 600` to preview the configured G-code move
template for each controller. This command displays the generated lines without
opening a controller connection.

The optional `controller` feature can query the controller position over the
serial or TCP connection saved in a machine configuration:

```sh
cargo run --locked --features controller -- controller-position path/to/machine.xml \
  --driver DRIVER_ID
```

This sends the selected driver's configured position query. A serial port
override is available with `--serial-port`. The output contains each reported
axis in millimeters or degrees. `--wait-for-idle` waits for the configured
motion completion response before querying position. `--nozzle NOZZLE_ID`
adds its nozzle pose when all mapped axes are reported by the selected driver.

Read a configured sensor using its actuator ID. The driver read pattern
must provide the named `Value` capture.

```sh
openpnp controller-actuator path/to/machine.xml --actuator ACTUATOR_ID
```

For setup, `controller-jog-xy` checks that all configured nozzles are within
their controller Safe Z zones and moves the X and Y axes only. Provide raw
controller X/Y coordinates and a feed rate. `--home` runs the configured raw
homing sequence first and verifies the reported X, Y and Z home coordinates.
Visual fiducial homing is a separate step.
The Rust desktop exposes the same operation under **Machine → Machine setup…**.

```sh
openpnp controller-jog-xy path/to/machine.xml --driver DRIVER_ID \
  --x-mm 10 --y-mm 10 --gcode-feed-mm-per-min 120 --home --confirm-prepared
```

After raw homing, position the head camera above the homing fiducial at Safe Z.
`controller-visual-home` captures and measures the fiducial using the local
vision service. The command applies the measured X/Y shift within the supplied
distance limit and verifies the updated controller coordinates.
Supply `--approach-feed-mm-per-min` to have the controller move the head camera
to the configured fiducial at Safe Z and verify the resulting position before capture.
With an approach feed rate, `--home` can run and verify the raw homing sequence
first, using the same controller session as the visual correction.
In the Rust desktop, open **Machine → Machine setup… → Visual homing** and
select the head camera device and correction limit before applying the shift.

```sh
openpnp controller-visual-home path/to/machine.xml --driver DRIVER_ID \
  --device 0 --max-correction-mm 2 --confirm-prepared
```

After homing, use `controller-rebase-rotation` if rotary coordinates are outside
their configured range by whole turns. The command checks Safe Z, uses the
driver's configured `G92` template for the rotary axes, and verifies the
reported position afterward. It issues no axis move. In the desktop, use
**Normalize rotary coordinates** in the Safe Z setup dialog.

```sh
openpnp controller-rebase-rotation path/to/machine.xml --driver DRIVER_ID \
  --confirm-prepared
```

Use `configure-controller` to save a machine XML copy with a different endpoint.
Keep the copy in the configuration folder so associated files remain available.

```sh
openpnp configure-controller path/to/machine.xml --driver DRIVER_ID \
  --output path/to/machine-updated.xml tcp --host controller.local --port 23
```

For serial, use `serial --port PORT --baud BAUD` in place of `tcp` and its
options. The source and existing destination files are preserved.

Preview a saved path for loading a nozzle tip from a passive rack. Add
`--unload` to preview the reverse path. The preview checks the saved rack
waypoints, Safe Z and controller limits. `--use-saved-vision-offset` previews
the saved XY rack calibration for Manual or MachineHome calibration triggers.
Racks with actuators and calibration during the change require additional support.

```sh
openpnp tip-change-preview path/to/machine.xml --nozzle NOZZLE_ID \
  --tip TIP_ID --gcode-feed-mm-per-min 120
```

On a homed single-nozzle machine carrying no part and using a supported passive rack,
`controller-tip-change` can execute the saved route from Safe Z. Verify the
physical tip and rack afterward, then use `finalize-tip-change` to save the
mounted-tip state. The motion receipt keeps the controller reserved until
finalization. If the motion fails, inspect the machine and reconcile the
physical tip state before clearing the retained reservation.
In the desktop, open **Machine → Machine setup… → Passive tip change** to run
the operation or open a receipt and confirm the physical tip state.

```sh
openpnp controller-tip-change path/to/machine.xml --driver DRIVER_ID \
  --nozzle NOZZLE_ID --tip TIP_ID --gcode-feed-mm-per-min 120 \
  --receipt tip-change.json --confirm-prepared
openpnp finalize-tip-change path/to/machine.xml \
  --receipt tip-change.json --confirm-tip-state
```

### Live job execution

`openpnp run JOB --config CONFIG --driver DRIVER_ID --gcode-feed-mm-per-min RATE
--output RESULT --confirm-prepared` executes the supported live job setup.
Home and register the board before running it. Load the configured nozzle tip,
clear the work area and prepare the feeder. `--measurements` applies a saved
fiducial measurement CSV. Choose **Job → Run on machine…** for the same
execution path in the Rust desktop application. The live path supports one
configured G-code driver. For a `GcodeAsyncDriver`, reported location
confirmation must be enabled. Rust verifies the reported endpoint after each
move before dispatching the next action. Supported head layouts include one
reference nozzle or two opposing reference nozzles sharing a bounded Z axis,
one millimeter G-code controller, fixed tube feeders, supported Boolean or
numeric auto-feeders, Schultz feeders, and supported tray and strip feeders.
Slot auto-feeders and slot Schultz feeders use the installed feeder's part ID
and rotated pick offset from the saved bank assignment. Slot auto-feeders
also support `Disable` and `SkipNext`. A confirmed pick consumes `SkipNext`.
The live runner uses calibrated absolute PartOn and PartOff vacuum measurements.
For automatic nozzle-tip changes, the live runner supports the same passive rack
subset as `tip-change-preview`. A job with tip changes requires one nozzle and
no DirectionalSneakUp backlash compensation. The runner unloads the mounted tip
before loading the next, verifies each rack waypoint position, and saves the
confirmed tip in `machine.xml`. Rack actuators, automatic tip calibration, and
saved vision offsets stop preflight before the controller opens.

For automatic board registration before feeding or placing, select
**Measure fiducials before placing** in the desktop. On the CLI, supply
`--fiducial-camera-device`, `--fiducial-camera`, `--fiducial-holder`
(repeatable), `--fiducial-diameter-mm` and `--fiducial-search-radius-mm`
in place of `--measurements`. Rust measures the selected holders in the same
controller session and checks the updated job routes before the first pick.

With two nozzles, the runner completes each pick and place before starting the
next pair. A tray, rotated tray or supported strip feeder starts at its saved pocket count,
updates `machine.xml` after each confirmed pick and refuses a pocket beyond
its configured capacity. For a strip with vision enabled, select the device
for the configured down-looking camera with `--strip-camera-device` or the
desktop's **Strip camera device** field. The runner moves the camera at Safe Z,
verifies its reported position and takes a fresh frame to correct the pick.
Keep the strip illuminated for capture. Parallax capture is pending.

When `ReferenceBottomVision` is enabled, select the fixed upward-looking camera
with `--bottom-camera-device` or **Bottom camera device** in the desktop. The
local vision service uses port 8010 by default. The runner checks the actual
inspection position, uses the calibrated image to correct the placement and
checks the correction against the nozzle tip's saved pick tolerance.

For `DirectionalSneakUp`, start the compensated X/Y axes at their configured
reference position. The runner checks the backlash preposition and corrected
endpoint against the soft limits and limits the feed rate of the final move.

The runner waits for motion completion and verifies the vacuum state before
confirming a placement. It writes the resulting job beside the original and
syncs a `RESULT.run.jsonl` journal throughout the run. Ctrl+C stops dispatch
between controller actions. If the run stops after dispatch, the configuration
retains a `.openpnp-rust-live.lock` file. Inspect the machine, feeder and last
operation in the journal before removing the reservation. To export a job copy
with the confirmed placements, run `openpnp recover-run JOURNAL --output RESULT`.

Import a KiCad position file as an OpenPnP board:

```sh
cargo run --locked -- import samples/kicad-example-F.Cu.pos \
  --format kicad-pos --name Example --width-mm 150 --height-mm 90 > example.board.xml
```

Choose `kicad-csv` for KiCad CSV or `altium-csv` for Altium CSV. For KiCad
exports with unmirrored bottom X coordinates, pass `--unmirrored-bottom-x`.
Enter the PCB's actual dimensions for bottom-side job positioning. The default
part ID is `footprint-value`. Use `--value-only` to match a library that uses
values as IDs.

Create a job from an existing board and save an updated placement state:

```sh
cargo run --locked -- create-job example.board.xml --output example.job.xml
cargo run --locked -- set-placement example.job.xml --board Brd1 --placement C1 \
  --placed true --output resumed.job.xml
```

Use `--panel` when creating a job from a panel definition, and supply placement
coordinates with `--x-mm`, `--y-mm`, `--z-mm` and `--rotation-deg`. Job edits
write a new file beside the source to preserve relative board and panel paths.

Open the Rust desktop job viewer with a sample job:

```sh
cargo run --locked --features desktop --bin openpnp-desktop -- \
  samples/pnp-test/pnp-test-panelized.job.xml
```

Open another job from the toolbar or drop its XML file into the window.
The preview shows nominal placement positions, rectangular board bounds and
available fiducials. Scroll to zoom, drag to pan, and click a placement to
inspect its coordinates and change its enabled or placed state. Use **Job → Save
copy…** to save those edits.

Choose **Job → Simulate…** to run with the selected machine configuration.
For a complete offline example, open the panelized job from
`src/test/resources/config/JobProcessorTest` and select that same folder in
the **Machine** menu.
Choose **Job → Simulate with measured fiducials…** to apply a measurement CSV
to playback and its G-code preview. The open job retains its saved geometry.
Use **Step** for one operation or **Run** for automatic playback. **Pause**
and **Resume** preserve progress. **Abort** ends this run. No commands are
sent to hardware.

For configurations with calibrated part heights, modeled pick positions,
nozzle axes, Safe Z zones and G-code move templates, enter a feed rate and
choose **Preview G-code** before starting playback. Hover over a pick or
place to see the approach, contact and retract commands for each driver.
Tip changes remain logical operations. If a waypoint cannot be calculated,
the window explains why.

Under **Mock outputs**, **Boolean vacuum valve** adds valve commands and the combined
nozzle and tip dwell time between contact and retract. It requires a preloaded
reference tip, an explicit Boolean actuator and distinct on/off commands.
With a head pump in `PartOn` mode (the default), the preview starts the pump
before opening the first valve and includes the configured startup wait.
After closing the last valve it switches off the pump, then applies the place
dwell. A `pump` event carries the wait that follows it in `dwell_ms`. Pump
mode `None` omits those events. The preview rejects shared actuator IDs or
identical driver command sequences across pump, valve and feeder roles.
Deferred pump modes, vacuum sensing, analog vacuum and blow-off are unsupported.

**Auto-feeder** previews `ReferenceAutoFeeder` commands before the pick and
optional post-pick commands after retract. The preview resolves saved actuator
names on the head first and then on the machine. An omitted value defaults to
zero. A nonzero value means on for a Boolean actuator. Numeric actuators use
the saved `ACTUATE_DOUBLE_COMMAND` template. Live numeric commands are limited
to validated `M42` and `M106` outputs. `SkipNext` omits one feed command per feeder and
`Disable` omits all feed commands. Both preserve post-pick commands.
With `move-before-feed="true"`, the preview moves the pick approach to the
feed step, before actuator commands. A skipped feed leaves the approach in
the pick step. This requires a reference nozzle in `AbsolutePartAngle` or
`PlacementAngle` mode, controller X/Y/Z axes and a Safe Z above the saved pick height. The preview
checks the feeder position and rotation against the approach and converts
the controller coordinates back to a nozzle pose for verification.
Other feeder classes remain logical.

Deselect mock outputs to return to logical playback after a failed preview.
The preview does not verify physical hardware or timing.

After at least one simulated placement, pause or end playback and choose
**Export simulated job…**. Save the new `*-simulated.job.xml` beside its
source. It includes staged edits and completed simulated placements. The
open job stays unchanged. Reopen the copy and simulate again to plan the
remaining placements from the saved machine configuration. Feeder counters
and nozzle state are not checkpointed. These copies are for offline review
only. Third-party XML editors may remove the simulation warning comment.

Open **Camera…** in the desktop toolbar, then **Find cameras** to list
video inputs. Select an input and click **Capture** for a single raw frame.
To apply saved transforms, use **Load machine.xml…** and choose a camera
profile before capturing.
Profiles are validated when loaded. Reload the file after edits. An invalid
transform disables capture for that profile. Missing scale leaves pixel
measurements available. Hover over the image to read coordinates and, with
a valid default calibration, offsets from the frame center in millimeters.

**Repeat** captures a new frame 1, 2 or 5 seconds after the last one finishes.
**Stop**, closing or collapsing the preview, or a capture error ends the loop.
A capture in progress may still finish. Use **Save PNG…** while stopped to
save the current full-resolution frame to a new file, including any applied
transforms. Discovery and capture run in the background. FFmpeg must be on
the desktop application's `PATH`. The preview does not move the machine or
control lights.

To work offline, choose **Open image → Raw image…** for a PNG or JPEG
that needs the selected profile's transforms. Use **Prepared image…** for
a frame that already has those transforms, such as a saved preview PNG.
Opening images requires neither FFmpeg nor a connected camera.

To measure job fiducials for alignment:

1. Open a job and load a calibrated, downward-looking camera profile. Use
   images taken at the profile's default calibration plane. The transformed
   image axes must be aligned with the machine.
2. Open or capture a frame, stop repeated capture, and enable **Measure job
   fiducials**. Select the holder and mark. Enter the actual machine X and Y
   in millimeters of the image center at the time of exposure.
3. Click the fiducial center. Adjust the original pixel coordinates if needed,
   review the calculated machine position and click **Record measurement**.
   Repeat for at least two marks on each holder you want to align. Loading
   a different frame clears its camera position and selected pixel.
4. **Export CSV…** writes only the recorded marks to a new file after the
   alignment fit succeeds. Choose **Job → Simulate with measured fiducials…**
   and select that CSV, or pass it to `plan --measurements`.

To inspect a captured frame in the desktop app, stop repeated capture,
select **Bottom vision** or **Homing** and click **Analyze**. This sends
the full image to the local vision service on the displayed port. The
preview shows detected centers, housing outlines when available, and
calibrated measurements when the profile has a valid default scale.
Overlays are excluded from saved PNGs.

With the existing Python vision service running, the Rust client can report
model status and run a vision task on a saved PNG camera frame:

```sh
cargo run --locked -- vision health
cargo run --locked -- vision infer vision-service/tests/images/fixture.png --task bottom-vision
cargo run --locked -- vision infer vision-service/tests/images/fixture.png --task homing
```

For a machine configured with `ResetToFiducialLocation`, measure the homing
fiducial in a prepared PNG using the camera's actual XY position at exposure.
Use `--device` in place of the PNG to capture a frame from the configured head
camera. The JSON report gives the measured position and the XY coordinate
shift. Applying the shift to the controller is a separate operation.

```sh
openpnp vision homing-measurement homing.png --machine path/to/machine.xml \
  --camera-x-mm 10 --camera-y-mm 15
```

These commands use the versioned loopback service on port 8010 by default.
Synthetic weights are intended for integration tests.

Add `--machine path/to/machine.xml --camera CAMERA_ID` to an inference command
to convert its center and geometry to machine units using the saved camera
calibration. Saved images should already have OpenPnP's camera crop and flip
applied. For depth-dependent scales, use `--object-z-mm` and supply
`--camera-z-mm` when the camera is mounted on a physical Z axis.

Run `cargo run --locked -- camera-devices` to list the capture backend and
video inputs as JSON. Pass the selected entry's `device` string as `--device`.
On macOS and Windows the list comes from FFmpeg. Linux lists video nodes
from `/sys/class/video4linux` that exist in `/dev`. Some nodes may provide
metadata only. Listing an input does not verify capture permissions or format.

Capture one frame and apply the saved camera transforms with FFmpeg on your
`PATH`. The capture times out after 10 seconds. Use `--camera` for the
OpenPnP camera ID and `--device` for the physical input. On macOS, supply
an AVFoundation video index as shown below. On Windows, use a DirectShow
device name such as `"USB Camera"`. On Linux, use a V4L2 path such as
`/dev/video0`.

```sh
cargo run --locked -- camera-capture --device 0 --machine path/to/machine.xml \
  --camera CAMERA_ID > prepared.png
```

Use the same device and camera options in place of a PNG path to send a
freshly captured frame to the vision service. The command applies the camera
transforms once and reports calibrated offsets alongside the detection.

```sh
cargo run --locked -- vision infer --device 0 --machine path/to/machine.xml \
  --camera CAMERA_ID --task homing
```

Prepare a raw frame with the saved camera transforms:

```sh
cargo run --locked -- camera-frame raw.png --machine path/to/machine.xml \
  --camera CAMERA_ID > prepared.png
```

In Windows PowerShell 5.1, redirect PNG output from `camera-frame` and
`camera-capture` inside `cmd.exe`. PowerShell's own `>` converts the binary
data to text and corrupts the PNG.

```powershell
cmd.exe /c 'cargo run --locked -- camera-frame raw.png --machine path/to/machine.xml --camera CAMERA_ID > prepared.png'
```

Both commands support the camera's crop, white balance, legacy lens calibration,
resize, rotation, offset, and flips. For an advanced calibration profile,
use a camera frame already processed by OpenPnP.

Measure suction bore focus in saved frames or a single bottom-camera capture:

```sh
cargo run --locked -- nozzle-focus --tip N045 capture-1.png capture-2.png
cargo run --locked -- nozzle-focus --tip N045 --device 0 \
  --machine path/to/machine.xml --camera CAMERA_ID
```

The report includes the detected center, diameter and normalized sharpness.
Supply `--center-x`, `--center-y` and `--radius-px` to inspect a bore near a
known image position. An optional `--expected-diameter-px` constrains the fit.

Detect a strip feeder's sprocket row in a calibrated frame:

```sh
cargo run --locked -- tape-vision tape.png --mm-per-pixel-x 0.05 --mm-per-pixel-y 0.0625
cargo run --locked -- tape-vision --device 0 --machine path/to/machine.xml \
  --camera CAMERA_ID
```

For a saved tape image, supply both pixel scales or use `--machine` and
`--camera` to read the calibration. Live capture always uses that calibration.
The same depth options as for `vision infer` apply.

Set `--lateral-distance-mm` to the expected offset from the pocket center to the
sprocket row. Use `--tape-start` if the reference point can lie on the row.
The fitted points and step are reported in millimeters from the upper-left
corner of the image.

## Contributing

![Build Status](https://github.com/openpnp/openpnp/workflows/Build%20and%20Deploy%20OpenPnP/badge.svg)
[![Help Wanted](https://img.shields.io/github/issues-raw/openpnp/openpnp/help-wanted.svg?label=help-wanted&colorB=5319e7)](https://github.com/openpnp/openpnp/labels/help-wanted)
[![Bugs](https://img.shields.io/github/issues-raw/openpnp/openpnp/bug.svg?label=bugs&colorB=D9472F)](https://github.com/openpnp/openpnp/labels/bug)
[![Feature Requests](https://img.shields.io/github/issues-raw/openpnp/openpnp/feature-request.svg?label=feature-requests&colorB=bfd4f2)](https://github.com/openpnp/openpnp/labels/feature-request)
[![Enhancements](https://img.shields.io/github/issues-raw/openpnp/openpnp/enhancement.svg?label=enhancements&colorB=0052cc)](https://github.com/openpnp/openpnp/labels/enhancement)


Before starting work on a pull request, please read: https://github.com/openpnp/openpnp/wiki/Developers-Guide#contributing

Summary of guidelines:

* One pull request per issue.
* Describe the change.
* Follow the coding style.
* Include tests and documentation.
* Think of the big picture.

## Thanks

Thanks to ej-technologies for providing an install4j license for earlier OpenPnP releases.
