//! Fiducial contract ported from `org.openpnp.model.Fiducial`.
//!
//! Modern OpenPnP files store fiducials as [`Placement`](super::Placement)
//! records with [`PlacementType::Fiducial`](super::PlacementType::Fiducial).
//! This trait keeps the Java contract for callers that only need the mark's
//! board-local location.

use super::Location;

/// An identifying mark on a board that can locate the board for placement.
///
/// Mirrors `org.openpnp.model.Fiducial`.
pub trait Fiducial {
    /// Board-local position and rotation of the fiducial mark.
    fn location(&self) -> Location;
}
