//! OpenPnP project data and hardware-independent job planning.

pub mod alignment;
pub mod camera;
pub mod camera_image;
#[cfg(feature = "controller")]
pub mod controller;
mod feeder;
pub mod gcode;
pub mod geometry;
mod image_tools;
pub mod import;
pub mod job;
pub mod machine;
pub mod motion;
pub mod nozzle;
pub mod routes;
pub mod simulation;
pub mod tape_vision;
pub mod vision;
mod xml;
