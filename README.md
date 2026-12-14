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

Run a job offline against a matching OpenPnP configuration:

```sh
cargo run --locked -- simulate \
  src/test/resources/config/JobProcessorTest/pnp-test-panelized.job.xml \
  --config src/test/resources/config/JobProcessorTest
```

The simulator reads `parts.xml`, `packages.xml` and `machine.xml`. It selects
an enabled feeder, a nozzle on the default head, and a compatible tip, then
writes the logical feed, pick and place sequence as JSON. It uses saved
nominal placements and assumes every simulated pick succeeds. Fixed feeders
provide their saved pick coordinates. Strip and tray feeders advance their
pocket counters in memory, and the simulator selects the next enabled feeder
when a tray or strip reaches its configured capacity.

Add `--motion` to a simulation with configured nozzle axes and Safe Z zones
to preview approach, contact, and retract waypoints in controller coordinates.
Supply `--gcode-feed-mm-per-min 600` to include G-code for those waypoints.
The trace is an offline preview of saved positions and part heights.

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
axis in millimeters or degrees.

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
copy…** to save those edits or **Job → Simulate…** to inspect the feed, pick,
and place sequence against an existing OpenPnP configuration folder. Live
camera processing, machine setup, and hardware control are still provided by
the Java application.

With the existing Python vision service running, the Rust client can report
model status and run a vision task on a saved PNG camera frame:

```sh
cargo run --locked -- vision health
cargo run --locked -- vision infer vision-service/tests/images/fixture.png --task bottom-vision
cargo run --locked -- vision infer vision-service/tests/images/fixture.png --task homing
```

These commands use the versioned loopback service on port 8010 by default.
Synthetic weights are intended for integration tests.

Add `--machine path/to/machine.xml --camera CAMERA_ID` to an inference command
to convert its center and geometry to machine units using the saved camera
calibration. The input should already have OpenPnP's camera crop and flip
applied. For depth-dependent scales, use `--object-z-mm` and supply
`--camera-z-mm` when the camera is mounted on a physical Z axis.

Prepare a raw frame with the saved camera transforms:

```sh
cargo run --locked -- camera-frame raw.png --machine path/to/machine.xml \
  --camera CAMERA_ID > prepared.png
```

This supports the camera's crop, white balance, legacy lens calibration,
resize, rotation, offset, and flips. For an advanced calibration profile,
use a camera frame already processed by OpenPnP.

Measure suction bore focus from saved bottom-camera frames:

```sh
cargo run --locked -- nozzle-focus --tip N045 capture-1.png capture-2.png
```

The report includes the detected center, diameter and normalized sharpness.
Supply `--center-x`, `--center-y` and `--radius-px` to inspect a bore near a
known image position. An optional `--expected-diameter-px` constrains the fit.

Detect a strip feeder's sprocket row in a calibrated frame:

```sh
cargo run --locked -- tape-vision tape.png --mm-per-pixel-x 0.05 --mm-per-pixel-y 0.0625
```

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

Many thanks to ej-technologies for providing a complimentary license of install4j. install4j
creates high quality, professional installers for Java applications.

More information at http://www.ej-technologies.com/products/install4j/overview.html.
