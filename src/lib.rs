//! OpenPnP project data and hardware-independent job planning.

pub mod alignment;
pub mod camera;
pub mod camera_image;
pub mod capture;
pub mod configuration;
#[cfg(feature = "controller")]
pub mod controller;
pub mod feeder;
pub mod gcode;
pub mod geometry;
pub mod gerber;
mod image_tools;
pub mod import;
pub mod job;
pub mod kicad_mod;
pub mod machine;
pub mod model;
pub mod motion;
pub mod motion_profile;
pub mod nozzle;
pub mod photon;
pub mod routes;
pub mod runtime;
pub mod simulation;
pub mod spi;
pub mod tape_vision;
pub mod vision;
mod xml;
