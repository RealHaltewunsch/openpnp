//! Feeder panel and lossless saved-feeder editing dialogs.

use std::path::Path;

use openpnp::{
    configuration::{
        FeederLocation, FeederSettings, FeederValues, add_feeder, feeder_values_file,
        remove_feeder, update_feeder,
    },
    feeder::FeedOptions,
    model::Length,
};

use super::*;

const FEEDERS_KEY: &str = "feeders";
const FEEDERS_DIALOG_KEY: &str = "feeders_edit_dialog";
const FEEDERS_WINDOW_KEY: &str = "feeders_edit_window";
const FEEDERS_FRAME_KEY: &str = "feeders_edit_dialog_frame";
const DEFAULT_FEEDER_CLASS: &str = "org.openpnp.machine.reference.feeder.ReferenceAutoFeeder";
const FEEDER_CLASSES: [(&str, &str); 17] = [
    (
        "Auto feeder",
        "org.openpnp.machine.reference.feeder.ReferenceAutoFeeder",
    ),
    (
        "Tube feeder",
        "org.openpnp.machine.reference.feeder.ReferenceTubeFeeder",
    ),
    (
        "Strip feeder",
        "org.openpnp.machine.reference.feeder.ReferenceStripFeeder",
    ),
    (
        "Push-pull feeder",
        "org.openpnp.machine.reference.feeder.ReferencePushPullFeeder",
    ),
    (
        "Blinds feeder",
        "org.openpnp.machine.reference.feeder.BlindsFeeder",
    ),
    (
        "Tray feeder",
        "org.openpnp.machine.reference.feeder.ReferenceTrayFeeder",
    ),
    (
        "Rotated tray feeder",
        "org.openpnp.machine.reference.feeder.ReferenceRotatedTrayFeeder",
    ),
    (
        "Loose part feeder",
        "org.openpnp.machine.reference.feeder.ReferenceLoosePartFeeder",
    ),
    (
        "Advanced loose part feeder",
        "org.openpnp.machine.reference.feeder.AdvancedLoosePartFeeder",
    ),
    (
        "Heap feeder",
        "org.openpnp.machine.reference.feeder.ReferenceHeapFeeder",
    ),
    (
        "Rapid placer feeder",
        "org.openpnp.machine.rapidplacer.RapidFeeder",
    ),
    (
        "Schultz feeder",
        "org.openpnp.machine.reference.feeder.SchultzFeeder",
    ),
    (
        "Slot auto feeder",
        "org.openpnp.machine.reference.feeder.ReferenceSlotAutoFeeder",
    ),
    (
        "Slot Schultz feeder",
        "org.openpnp.machine.reference.feeder.SlotSchultzFeeder",
    ),
    (
        "Drag feeder (legacy)",
        "org.openpnp.machine.reference.feeder.ReferenceDragFeeder",
    ),
    (
        "Lever feeder (legacy)",
        "org.openpnp.machine.reference.feeder.ReferenceLeverFeeder",
    ),
    ("Photon feeder", "org.openpnp.machine.photon.PhotonFeeder"),
];
const FEEDER_UNITS: [LengthUnit; 7] = [
    LengthUnit::Meters,
    LengthUnit::Centimeters,
    LengthUnit::Millimeters,
    LengthUnit::Feet,
    LengthUnit::Inches,
    LengthUnit::Mils,
    LengthUnit::Microns,
];
const MILLIMETERS_INDEX: usize = 2;

#[derive(Clone)]
struct FeederRow {
    id: String,
    name: String,
    part_id: Option<String>,
    enabled: bool,
    feed_retries: u32,
    pick_retries: u32,
    class_name: Option<String>,
    feed_options: Option<String>,
    location: Option<String>,
    saved_state: Vec<String>,
}

#[derive(Clone, Debug)]
struct LengthForm {
    value: String,
    units: usize,
}

impl LengthForm {
    fn from_option(value: Option<Length>) -> Self {
        Self {
            value: value
                .map(|length| format_feeder_number(length.value()))
                .unwrap_or_default(),
            units: value
                .and_then(Length::units)
                .map(feeder_unit_index)
                .unwrap_or(MILLIMETERS_INDEX),
        }
    }

    fn to_option(&self, label: &str) -> Result<Option<Length>, String> {
        parse_optional_length(label, &self.value, self.units)
    }
}

#[derive(Clone, Debug)]
struct OptionalLocationForm {
    present: bool,
    units: usize,
    x: String,
    y: String,
    z: String,
    rotation: String,
}

impl OptionalLocationForm {
    fn from_option(location: Option<FeederLocation>) -> Self {
        match location {
            Some(location) => Self::from_location(location),
            None => Self {
                present: false,
                units: MILLIMETERS_INDEX,
                x: "0".to_owned(),
                y: "0".to_owned(),
                z: "0".to_owned(),
                rotation: "0".to_owned(),
            },
        }
    }

    fn from_location(location: FeederLocation) -> Self {
        Self {
            present: true,
            units: feeder_unit_index(location.units),
            x: format_feeder_number(location.x),
            y: format_feeder_number(location.y),
            z: format_feeder_number(location.z),
            rotation: format_feeder_number(location.rotation),
        }
    }

    fn to_option(&self, label: &str) -> Result<Option<FeederLocation>, String> {
        if !self.present {
            return Ok(None);
        }
        let units = FEEDER_UNITS
            .get(self.units)
            .copied()
            .ok_or_else(|| format!("{label}: select valid length units."))?;
        Ok(Some(FeederLocation {
            units,
            x: parse_required_number(&format!("{label} X"), &self.x)?,
            y: parse_required_number(&format!("{label} Y"), &self.y)?,
            z: parse_required_number(&format!("{label} Z"), &self.z)?,
            rotation: parse_required_number(&format!("{label} rotation"), &self.rotation)?,
        }))
    }
}

#[derive(Clone, Debug)]
struct FeederSettingsForm {
    vision_enabled: Option<bool>,
    actuator_name: String,
    actuator_value: String,
    post_pick_actuator_name: String,
    post_pick_actuator_value: String,
    move_before_feed: Option<bool>,
    recycle_support: Option<bool>,
    tape_type: String,
    part_pitch: String,
    part_pitch_units: usize,
    tape_width: String,
    tape_width_units: usize,
    feed_pitch: String,
    feed_pitch_units: usize,
    feed_multiplier: String,
    address: String,
    pitch: String,
    cover_type: String,
    cover_actuation: String,
    pocket_count: String,
    first_pocket: String,
    last_pocket: String,
    pocket_pitch: String,
    pocket_pitch_units: usize,
    pocket_size: String,
    pocket_size_units: usize,
    feeder_extent: String,
    feeder_extent_units: usize,
    tray_count_x: String,
    tray_count_y: String,
    peel_off_actuator_name: String,
    drag_vision_enabled: Option<bool>,
    vision_template_image_name: String,
    feed_speed: String,
    backoff_distance: LengthForm,
    feed_start_location: OptionalLocationForm,
    feed_end_location: OptionalLocationForm,
    feed_mid1_location: OptionalLocationForm,
    feed_mid2_location: OptionalLocationForm,
    feed_mid3_location: OptionalLocationForm,
    hole1_location: OptionalLocationForm,
    hole2_location: OptionalLocationForm,
    reference_hole_location: OptionalLocationForm,
    last_hole_location: OptionalLocationForm,
    reference_hole_to_part_linear: LengthForm,
    max_feed_count: String,
    extrapolation_distance: LengthForm,
    parallax_diameter: LengthForm,
    parallax_angle: String,
    standard_eia_481: Option<bool>,
    fiducial1_location: OptionalLocationForm,
    fiducial2_location: OptionalLocationForm,
    fiducial3_location: OptionalLocationForm,
    tape_length: LengthForm,
    pocket_centerline: LengthForm,
    sprocket_pitch: LengthForm,
    edge_open_distance: LengthForm,
    edge_closed_distance: LengthForm,
    push_z_offset: LengthForm,
    push_speed: String,
    calibration_trigger: String,
    feeder_no: String,
    feeders_total: String,
    feeder_group_name: String,
    normalize: Option<bool>,
    tray_offsets: OptionalLocationForm,
    component_rotation_in_tray: String,
    photon_hardware_id: String,
    photon_part_pitch: String,
    photon_offset: OptionalLocationForm,
    move_while_feeding: Option<bool>,
    heap_drop_box_id: String,
    heap_box_depth: String,
    heap_last_feed_depth: String,
    heap_required_vacuum_difference: String,
    heap_throw_away_failed_feeds: String,
    heap_poke_for_parts: Option<bool>,
    way1_location: OptionalLocationForm,
    way2_location: OptionalLocationForm,
    way3_location: OptionalLocationForm,
}

impl FeederSettingsForm {
    fn from_settings(settings: &FeederSettings) -> Self {
        let number = |value: Option<f64>| value.map(format_feeder_number).unwrap_or_default();
        let integer = |value: Option<i32>| value.map(|value| value.to_string()).unwrap_or_default();
        let length = |value: Option<Length>| {
            value
                .map(|length| format_feeder_number(length.value()))
                .unwrap_or_default()
        };
        let units = |value: Option<Length>| {
            value
                .and_then(Length::units)
                .map(feeder_unit_index)
                .unwrap_or(MILLIMETERS_INDEX)
        };
        Self {
            vision_enabled: settings.vision_enabled,
            actuator_name: settings.actuator_name.clone().unwrap_or_default(),
            actuator_value: number(settings.actuator_value),
            post_pick_actuator_name: settings.post_pick_actuator_name.clone().unwrap_or_default(),
            post_pick_actuator_value: number(settings.post_pick_actuator_value),
            move_before_feed: settings.move_before_feed,
            recycle_support: settings.recycle_support,
            tape_type: settings.tape_type.clone().unwrap_or_default(),
            part_pitch: length(settings.part_pitch),
            part_pitch_units: units(settings.part_pitch),
            tape_width: length(settings.tape_width),
            tape_width_units: units(settings.tape_width),
            feed_pitch: length(settings.feed_pitch),
            feed_pitch_units: units(settings.feed_pitch),
            feed_multiplier: settings
                .feed_multiplier
                .map(|value| value.to_string())
                .unwrap_or_default(),
            address: settings.address.clone().unwrap_or_default(),
            pitch: integer(settings.pitch),
            cover_type: settings.cover_type.clone().unwrap_or_default(),
            cover_actuation: settings.cover_actuation.clone().unwrap_or_default(),
            pocket_count: integer(settings.pocket_count),
            first_pocket: integer(settings.first_pocket),
            last_pocket: integer(settings.last_pocket),
            pocket_pitch: length(settings.pocket_pitch),
            pocket_pitch_units: units(settings.pocket_pitch),
            pocket_size: length(settings.pocket_size),
            pocket_size_units: units(settings.pocket_size),
            feeder_extent: length(settings.feeder_extent),
            feeder_extent_units: units(settings.feeder_extent),
            tray_count_x: integer(settings.tray_count_x),
            tray_count_y: integer(settings.tray_count_y),
            peel_off_actuator_name: settings.peel_off_actuator_name.clone().unwrap_or_default(),
            drag_vision_enabled: settings.drag_vision_enabled,
            vision_template_image_name: settings
                .vision_template_image_name
                .clone()
                .unwrap_or_default(),
            feed_speed: number(settings.feed_speed),
            backoff_distance: LengthForm::from_option(settings.backoff_distance),
            feed_start_location: OptionalLocationForm::from_option(settings.feed_start_location),
            feed_end_location: OptionalLocationForm::from_option(settings.feed_end_location),
            feed_mid1_location: OptionalLocationForm::from_option(settings.feed_mid1_location),
            feed_mid2_location: OptionalLocationForm::from_option(settings.feed_mid2_location),
            feed_mid3_location: OptionalLocationForm::from_option(settings.feed_mid3_location),
            hole1_location: OptionalLocationForm::from_option(settings.hole1_location),
            hole2_location: OptionalLocationForm::from_option(settings.hole2_location),
            reference_hole_location: OptionalLocationForm::from_option(
                settings.reference_hole_location,
            ),
            last_hole_location: OptionalLocationForm::from_option(settings.last_hole_location),
            reference_hole_to_part_linear: LengthForm::from_option(
                settings.reference_hole_to_part_linear,
            ),
            max_feed_count: settings
                .max_feed_count
                .map(|value| value.to_string())
                .unwrap_or_default(),
            extrapolation_distance: LengthForm::from_option(settings.extrapolation_distance),
            parallax_diameter: LengthForm::from_option(settings.parallax_diameter),
            parallax_angle: number(settings.parallax_angle),
            standard_eia_481: settings.standard_eia_481,
            fiducial1_location: OptionalLocationForm::from_option(settings.fiducial1_location),
            fiducial2_location: OptionalLocationForm::from_option(settings.fiducial2_location),
            fiducial3_location: OptionalLocationForm::from_option(settings.fiducial3_location),
            tape_length: LengthForm::from_option(settings.tape_length),
            pocket_centerline: LengthForm::from_option(settings.pocket_centerline),
            sprocket_pitch: LengthForm::from_option(settings.sprocket_pitch),
            edge_open_distance: LengthForm::from_option(settings.edge_open_distance),
            edge_closed_distance: LengthForm::from_option(settings.edge_closed_distance),
            push_z_offset: LengthForm::from_option(settings.push_z_offset),
            push_speed: number(settings.push_speed),
            calibration_trigger: settings.calibration_trigger.clone().unwrap_or_default(),
            feeder_no: integer(settings.feeder_no),
            feeders_total: integer(settings.feeders_total),
            feeder_group_name: settings.feeder_group_name.clone().unwrap_or_default(),
            normalize: settings.normalize,
            tray_offsets: OptionalLocationForm::from_option(settings.tray_offsets),
            component_rotation_in_tray: number(settings.component_rotation_in_tray),
            photon_hardware_id: settings.photon_hardware_id.clone().unwrap_or_default(),
            photon_part_pitch: settings
                .photon_part_pitch
                .map(|value| value.to_string())
                .unwrap_or_default(),
            photon_offset: OptionalLocationForm::from_option(settings.photon_offset),
            move_while_feeding: settings.move_while_feeding,
            heap_drop_box_id: settings.heap_drop_box_id.clone().unwrap_or_default(),
            heap_box_depth: number(settings.heap_box_depth),
            heap_last_feed_depth: number(settings.heap_last_feed_depth),
            heap_required_vacuum_difference: settings
                .heap_required_vacuum_difference
                .map(|value| value.to_string())
                .unwrap_or_default(),
            heap_throw_away_failed_feeds: settings
                .heap_throw_away_failed_feeds
                .map(|value| value.to_string())
                .unwrap_or_default(),
            heap_poke_for_parts: settings.heap_poke_for_parts,
            way1_location: OptionalLocationForm::from_option(settings.way1_location),
            way2_location: OptionalLocationForm::from_option(settings.way2_location),
            way3_location: OptionalLocationForm::from_option(settings.way3_location),
        }
    }

    fn apply_to(&self, short_class: &str, settings: &mut FeederSettings) -> Result<(), String> {
        match short_class {
            "ReferenceAutoFeeder" => {
                settings.actuator_name = trimmed_option(&self.actuator_name);
                settings.actuator_value =
                    parse_optional_number("Actuator value", &self.actuator_value)?;
                settings.post_pick_actuator_name = trimmed_option(&self.post_pick_actuator_name);
                settings.post_pick_actuator_value = parse_optional_number(
                    "Post-pick actuator value",
                    &self.post_pick_actuator_value,
                )?;
                settings.move_before_feed = self.move_before_feed;
                settings.recycle_support = self.recycle_support;
            }
            "SchultzFeeder" | "SlotSchultzFeeder" => {
                settings.actuator_name = trimmed_option(&self.actuator_name);
                settings.actuator_value =
                    parse_optional_number("Actuator value", &self.actuator_value)?;
                settings.post_pick_actuator_name = trimmed_option(&self.post_pick_actuator_name);
            }
            "ReferenceStripFeeder" => {
                settings.vision_enabled = self.vision_enabled;
                settings.tape_type = trimmed_option(&self.tape_type);
                settings.part_pitch =
                    parse_optional_length("Part pitch", &self.part_pitch, self.part_pitch_units)?;
                settings.tape_width =
                    parse_optional_length("Tape width", &self.tape_width, self.tape_width_units)?;
                settings.reference_hole_location = self
                    .reference_hole_location
                    .to_option("Reference hole location")?;
                settings.last_hole_location =
                    self.last_hole_location.to_option("Last hole location")?;
                settings.reference_hole_to_part_linear = self
                    .reference_hole_to_part_linear
                    .to_option("Reference hole to part linear")?;
                settings.max_feed_count =
                    parse_optional_u64("Max feed count", &self.max_feed_count)?;
                settings.extrapolation_distance = self
                    .extrapolation_distance
                    .to_option("Extrapolation distance")?;
                settings.parallax_diameter =
                    self.parallax_diameter.to_option("Parallax diameter")?;
                settings.parallax_angle =
                    parse_optional_number("Parallax angle", &self.parallax_angle)?;
                settings.standard_eia_481 = self.standard_eia_481;
            }
            "ReferencePushPullFeeder" => {
                settings.actuator_name = trimmed_option(&self.actuator_name);
                settings.peel_off_actuator_name = trimmed_option(&self.peel_off_actuator_name);
                settings.part_pitch =
                    parse_optional_length("Part pitch", &self.part_pitch, self.part_pitch_units)?;
                settings.feed_pitch =
                    parse_optional_length("Feed pitch", &self.feed_pitch, self.feed_pitch_units)?;
                settings.feed_multiplier =
                    parse_optional_u64("Feed multiplier", &self.feed_multiplier)?;
                settings.calibration_trigger = trimmed_option(&self.calibration_trigger);
                settings.feed_start_location =
                    self.feed_start_location.to_option("Feed start location")?;
                settings.feed_end_location =
                    self.feed_end_location.to_option("Feed end location")?;
                settings.feed_mid1_location =
                    self.feed_mid1_location.to_option("Feed mid 1 location")?;
                settings.feed_mid2_location =
                    self.feed_mid2_location.to_option("Feed mid 2 location")?;
                settings.feed_mid3_location =
                    self.feed_mid3_location.to_option("Feed mid 3 location")?;
                settings.hole1_location = self.hole1_location.to_option("Hole 1 location")?;
                settings.hole2_location = self.hole2_location.to_option("Hole 2 location")?;
            }
            "ReferenceDragFeeder" | "ReferenceLeverFeeder" => {
                settings.actuator_name = trimmed_option(&self.actuator_name);
                settings.peel_off_actuator_name = trimmed_option(&self.peel_off_actuator_name);
                settings.part_pitch =
                    parse_optional_length("Part pitch", &self.part_pitch, self.part_pitch_units)?;
                settings.feed_speed = parse_optional_number("Feed speed", &self.feed_speed)?;
                settings.drag_vision_enabled = self.drag_vision_enabled;
                settings.vision_template_image_name =
                    trimmed_option(&self.vision_template_image_name);
                settings.feed_start_location =
                    self.feed_start_location.to_option("Feed start location")?;
                settings.feed_end_location =
                    self.feed_end_location.to_option("Feed end location")?;
                if short_class == "ReferenceDragFeeder" {
                    settings.backoff_distance =
                        self.backoff_distance.to_option("Backoff distance")?;
                }
            }
            "BlindsFeeder" => {
                settings.vision_enabled = self.vision_enabled;
                settings.cover_type = trimmed_option(&self.cover_type);
                settings.cover_actuation = trimmed_option(&self.cover_actuation);
                settings.pocket_count = parse_optional_i32("Pocket count", &self.pocket_count)?;
                settings.first_pocket = parse_optional_i32("First pocket", &self.first_pocket)?;
                settings.last_pocket = parse_optional_i32("Last pocket", &self.last_pocket)?;
                settings.pocket_pitch = parse_optional_length(
                    "Pocket pitch",
                    &self.pocket_pitch,
                    self.pocket_pitch_units,
                )?;
                settings.pocket_size = parse_optional_length(
                    "Pocket size",
                    &self.pocket_size,
                    self.pocket_size_units,
                )?;
                settings.feeder_extent = parse_optional_length(
                    "Feeder extent",
                    &self.feeder_extent,
                    self.feeder_extent_units,
                )?;
                settings.tape_length = self.tape_length.to_option("Tape length")?;
                settings.pocket_centerline =
                    self.pocket_centerline.to_option("Pocket centerline")?;
                settings.sprocket_pitch = self.sprocket_pitch.to_option("Sprocket pitch")?;
                settings.edge_open_distance =
                    self.edge_open_distance.to_option("Edge open distance")?;
                settings.edge_closed_distance = self
                    .edge_closed_distance
                    .to_option("Edge closed distance")?;
                settings.push_z_offset = self.push_z_offset.to_option("Push Z offset")?;
                settings.push_speed = parse_optional_number("Push speed", &self.push_speed)?;
                settings.feeder_no = parse_optional_i32("Feeder number", &self.feeder_no)?;
                settings.feeders_total = parse_optional_i32("Feeders total", &self.feeders_total)?;
                settings.feeder_group_name = trimmed_option(&self.feeder_group_name);
                settings.normalize = self.normalize;
                settings.fiducial1_location =
                    self.fiducial1_location.to_option("Fiducial 1 location")?;
                settings.fiducial2_location =
                    self.fiducial2_location.to_option("Fiducial 2 location")?;
                settings.fiducial3_location =
                    self.fiducial3_location.to_option("Fiducial 3 location")?;
            }
            "RapidFeeder" => {
                settings.address = trimmed_option(&self.address);
                settings.pitch = parse_optional_i32("Pitch", &self.pitch)?;
            }
            "ReferenceTrayFeeder" | "ReferenceRotatedTrayFeeder" => {
                settings.tray_count_x = parse_optional_i32("Tray count X", &self.tray_count_x)?;
                settings.tray_count_y = parse_optional_i32("Tray count Y", &self.tray_count_y)?;
                settings.tray_offsets = self.tray_offsets.to_option("Tray offsets")?;
                if short_class == "ReferenceRotatedTrayFeeder" {
                    settings.component_rotation_in_tray = parse_optional_number(
                        "Component rotation in tray",
                        &self.component_rotation_in_tray,
                    )?;
                }
            }
            "PhotonFeeder" => {
                settings.photon_hardware_id = trimmed_option(&self.photon_hardware_id);
                settings.photon_part_pitch =
                    parse_optional_i32("Photon part pitch", &self.photon_part_pitch)?;
                settings.photon_offset = self.photon_offset.to_option("Photon offset")?;
                settings.move_while_feeding = self.move_while_feeding;
            }
            "ReferenceHeapFeeder" => {
                settings.heap_drop_box_id = trimmed_option(&self.heap_drop_box_id);
                settings.heap_box_depth = parse_optional_number("Box depth", &self.heap_box_depth)?;
                settings.heap_last_feed_depth =
                    parse_optional_number("Last feed depth", &self.heap_last_feed_depth)?;
                settings.heap_required_vacuum_difference = parse_optional_i32(
                    "Required vacuum difference",
                    &self.heap_required_vacuum_difference,
                )?;
                settings.heap_throw_away_failed_feeds = parse_optional_i32(
                    "Failed-feed drop-box cleanup count",
                    &self.heap_throw_away_failed_feeds,
                )?;
                settings.heap_poke_for_parts = self.heap_poke_for_parts;
                settings.way1_location = self.way1_location.to_option("Waypoint 1")?;
                settings.way2_location = self.way2_location.to_option("Waypoint 2")?;
                settings.way3_location = self.way3_location.to_option("Waypoint 3")?;
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct FeederDialogState {
    original_id: Option<String>,
    id: String,
    name: String,
    class_name: String,
    enabled: bool,
    part_id: String,
    feed_retries: String,
    pick_retries: String,
    feed_options: FeedOptions,
    feed_count: String,
    location_present: bool,
    location_units: usize,
    location_x: String,
    location_y: String,
    location_z: String,
    location_rotation: String,
    base_settings: FeederSettings,
    settings: FeederSettingsForm,
    error: Option<String>,
}

impl FeederDialogState {
    fn new_add() -> Self {
        Self::new_add_for_class(DEFAULT_FEEDER_CLASS)
    }

    fn new_add_for_class(class_name: &str) -> Self {
        let values = FeederValues::default_for_class("", class_name);
        Self::from_parts(None, values)
    }

    fn new_edit(values: &FeederValues) -> Self {
        Self::from_parts(Some(values.id.clone()), values.clone())
    }

    fn from_parts(original_id: Option<String>, values: FeederValues) -> Self {
        let location = values.location;
        let units = location
            .map(|location| location.units)
            .unwrap_or(LengthUnit::Millimeters);
        Self {
            original_id,
            id: values.id,
            name: values.name.unwrap_or_default(),
            class_name: values.class_name,
            enabled: values.enabled,
            part_id: values.part_id.unwrap_or_default(),
            feed_retries: values.feed_retry_count.to_string(),
            pick_retries: values.pick_retry_count.to_string(),
            feed_options: values.feed_options,
            feed_count: values
                .feed_count
                .map(|count| count.to_string())
                .unwrap_or_default(),
            location_present: location.is_some(),
            location_units: feeder_unit_index(units),
            location_x: location
                .map(|location| format_feeder_number(location.x))
                .unwrap_or_else(|| "0".to_owned()),
            location_y: location
                .map(|location| format_feeder_number(location.y))
                .unwrap_or_else(|| "0".to_owned()),
            location_z: location
                .map(|location| format_feeder_number(location.z))
                .unwrap_or_else(|| "0".to_owned()),
            location_rotation: location
                .map(|location| format_feeder_number(location.rotation))
                .unwrap_or_else(|| "0".to_owned()),
            base_settings: values.settings.clone(),
            settings: FeederSettingsForm::from_settings(&values.settings),
            error: None,
        }
    }

    fn short_class(&self) -> &str {
        feeder_short_name(&self.class_name)
    }

    fn reset_class(&mut self, class_name: &str) {
        let mut next = Self::new_add_for_class(class_name);
        next.id = std::mem::take(&mut self.id);
        next.name = std::mem::take(&mut self.name);
        next.enabled = self.enabled;
        next.part_id = std::mem::take(&mut self.part_id);
        next.feed_retries = std::mem::take(&mut self.feed_retries);
        next.pick_retries = std::mem::take(&mut self.pick_retries);
        next.feed_options = self.feed_options;
        *self = next;
    }
}

#[derive(Clone, Debug)]
struct FeederDeleteState {
    id: String,
    error: Option<String>,
}

impl FeederDeleteState {
    fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
enum FeederDialog {
    Edit(Box<FeederDialogState>),
    Delete(FeederDeleteState),
}

impl FeederDialog {
    fn title(&self) -> String {
        match self {
            Self::Edit(state) if state.original_id.is_some() => "Edit feeder".to_owned(),
            Self::Edit(_) => "Add feeder".to_owned(),
            Self::Delete(_) => "Delete feeder".to_owned(),
        }
    }

    fn error(&self) -> Option<&str> {
        match self {
            Self::Edit(state) => state.error.as_deref(),
            Self::Delete(state) => state.error.as_deref(),
        }
    }

    fn set_error(&mut self, error: String) {
        match self {
            Self::Edit(state) => state.error = Some(error),
            Self::Delete(state) => state.error = Some(error),
        }
    }
}

fn feeder_dialog_id() -> egui::Id {
    egui::Id::new(FEEDERS_DIALOG_KEY)
}

fn set_feeder_dialog(ui: &egui::Ui, dialog: FeederDialog) {
    ui.data_mut(|data| data.insert_temp(feeder_dialog_id(), dialog));
}

fn feeder_unit_index(unit: LengthUnit) -> usize {
    FEEDER_UNITS
        .iter()
        .position(|candidate| *candidate == unit)
        .unwrap_or(MILLIMETERS_INDEX)
}

fn feeder_unit_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Meters => "Meters (m)",
        LengthUnit::Centimeters => "Centimeters (cm)",
        LengthUnit::Millimeters => "Millimeters (mm)",
        LengthUnit::Feet => "Feet (ft)",
        LengthUnit::Inches => "Inches (in)",
        LengthUnit::Mils => "Mils",
        LengthUnit::Microns => "Microns (µm)",
    }
}

fn feeder_length_units_name(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Meters => "Meters",
        LengthUnit::Centimeters => "Centimeters",
        LengthUnit::Millimeters => "Millimeters",
        LengthUnit::Feet => "Feet",
        LengthUnit::Inches => "Inches",
        LengthUnit::Mils => "Mils",
        LengthUnit::Microns => "Microns",
    }
}

fn format_feeder_number(value: f64) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else {
        value.to_string()
    }
}

fn feeder_short_name(class_name: &str) -> &str {
    class_name.rsplit('.').next().unwrap_or(class_name)
}

fn trimmed_option(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn feeder_class_label(class_name: &str) -> &str {
    FEEDER_CLASSES
        .iter()
        .find(|(_, class)| *class == class_name)
        .map(|(label, _)| *label)
        .unwrap_or_else(|| feeder_short_name(class_name))
}

fn parse_required_number(label: &str, text: &str) -> Result<f64, String> {
    let value = text
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("{label} must be a number."))?;
    if !value.is_finite() {
        return Err(format!("{label} must be a finite number."));
    }
    Ok(value)
}

fn parse_optional_number(label: &str, text: &str) -> Result<Option<f64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    parse_required_number(label, text).map(Some)
}

fn parse_optional_u64(label: &str, text: &str) -> Result<Option<u64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<u64>()
        .map(Some)
        .map_err(|_| format!("{label} must be a non-negative whole number."))
}

fn parse_optional_i32(label: &str, text: &str) -> Result<Option<i32>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<i32>()
        .map(Some)
        .map_err(|_| format!("{label} must be a whole number."))
}

fn parse_optional_length(
    label: &str,
    text: &str,
    units_index: usize,
) -> Result<Option<Length>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let units = FEEDER_UNITS
        .get(units_index)
        .copied()
        .ok_or_else(|| format!("{label}: select valid length units."))?;
    let value = parse_required_number(label, text)?;
    if value < 0.0 {
        return Err(format!("{label} must not be negative."));
    }
    Ok(Some(Length::new(value, units)))
}

fn parse_feeder_dialog(state: &FeederDialogState) -> Result<FeederValues, String> {
    let id = match &state.original_id {
        Some(id) => id.clone(),
        None => state.id.trim().to_owned(),
    };
    if id.is_empty() {
        return Err("Feeder ID must not be empty.".to_owned());
    }
    let class_name = state.class_name.trim().to_owned();
    if class_name.is_empty() {
        return Err("Select a feeder class.".to_owned());
    }
    let feed_retry_count = state
        .feed_retries
        .trim()
        .parse::<u32>()
        .map_err(|_| "Feed retry count must be a non-negative whole number.".to_owned())?;
    let pick_retry_count = state
        .pick_retries
        .trim()
        .parse::<u32>()
        .map_err(|_| "Pick retry count must be a non-negative whole number.".to_owned())?;
    let feed_count = state.feed_count.trim();
    let feed_count = if feed_count.is_empty() {
        None
    } else {
        Some(
            feed_count
                .parse::<u64>()
                .map_err(|_| "Feed count must be a non-negative whole number.".to_owned())?,
        )
    };
    let location = if state.location_present {
        let units = FEEDER_UNITS
            .get(state.location_units)
            .copied()
            .ok_or_else(|| "Select valid location units.".to_owned())?;
        Some(FeederLocation {
            units,
            x: parse_required_number("Location X", &state.location_x)?,
            y: parse_required_number("Location Y", &state.location_y)?,
            z: parse_required_number("Location Z", &state.location_z)?,
            rotation: parse_required_number("Location rotation", &state.location_rotation)?,
        })
    } else {
        None
    };
    let mut settings = state.base_settings.clone();
    state
        .settings
        .apply_to(state.short_class(), &mut settings)?;
    let values = FeederValues {
        id,
        name: trimmed_option(&state.name),
        class_name,
        enabled: state.enabled,
        part_id: trimmed_option(&state.part_id),
        feed_retry_count,
        pick_retry_count,
        feed_options: state.feed_options,
        feed_count,
        location,
        settings,
    };
    values.validate().map_err(|error| format!("{error:#}"))?;
    Ok(values)
}

fn apply_feeder_dialog_to_file(
    machine_path: &Path,
    dialog: &mut FeederDialog,
) -> Result<Option<String>, String> {
    match dialog {
        FeederDialog::Edit(state) => {
            let values = parse_feeder_dialog(state)?;
            if state.original_id.is_none() {
                add_feeder(machine_path, &values)
                    .map_err(|error| format!("Saving machine.xml:\n{error:#}"))?;
            } else {
                update_feeder(machine_path, &values)
                    .map_err(|error| format!("Saving machine.xml:\n{error:#}"))?;
            }
            Ok(Some(values.id))
        }
        FeederDialog::Delete(state) => {
            let id = state.id.trim().to_owned();
            if id.is_empty() {
                return Err("No feeder is selected.".to_owned());
            }
            remove_feeder(machine_path, &id)
                .map_err(|error| format!("Saving machine.xml:\n{error:#}"))?;
            Ok(None)
        }
    }
}

fn feeder_display_location(location: &FeederLocation) -> String {
    format!(
        "x {} y {} z {} rotation {} ({})",
        format_feeder_number(location.x),
        format_feeder_number(location.y),
        format_feeder_number(location.z),
        format_feeder_number(location.rotation),
        feeder_length_units_name(location.units)
    )
}

fn feeder_row_from_values(values: &FeederValues) -> FeederRow {
    let mut saved_state = Vec::new();
    if let Some(count) = values.feed_count {
        saved_state.push(format!("feed-count {count}"));
    }
    if let Some(tape_type) = &values.settings.tape_type {
        saved_state.push(format!("tape-type {tape_type}"));
    }
    for (label, length) in [
        ("part-pitch", values.settings.part_pitch),
        ("feed-pitch", values.settings.feed_pitch),
        ("tape-width", values.settings.tape_width),
    ] {
        if let Some(length) = length {
            let units = length.units().map(feeder_length_units_name).unwrap_or("?");
            saved_state.push(format!(
                "{label} {} {units}",
                format_feeder_number(length.value())
            ));
        }
    }
    for (label, value) in [
        ("actuator-name", values.settings.actuator_name.as_deref()),
        (
            "post-pick-actuator-name",
            values.settings.post_pick_actuator_name.as_deref(),
        ),
        ("cover-type", values.settings.cover_type.as_deref()),
        ("address", values.settings.address.as_deref()),
    ] {
        if let Some(value) = value {
            saved_state.push(format!("{label} {value}"));
        }
    }
    FeederRow {
        id: values.id.clone(),
        name: values.name.clone().unwrap_or_default(),
        part_id: values.part_id.clone(),
        enabled: values.enabled,
        feed_retries: values.feed_retry_count,
        pick_retries: values.pick_retry_count,
        class_name: Some(feeder_short_name(&values.class_name).to_owned()),
        feed_options: Some(values.feed_options.as_str().to_owned()),
        location: values
            .location
            .map(|location| feeder_display_location(&location)),
        saved_state,
    }
}

fn feeder_form_warnings(values: &FeederValues, configuration: &Configuration) -> Vec<String> {
    let part_defined = values
        .part_id
        .as_deref()
        .is_some_and(|id| configuration.part(id).is_some());
    let mut warnings = feeder_validation_messages(values.part_id.as_deref(), part_defined);
    let short = values.class_short_name();
    if matches!(
        short,
        "ReferenceAutoFeeder"
            | "ReferencePushPullFeeder"
            | "ReferenceDragFeeder"
            | "ReferenceLeverFeeder"
    ) && values
        .settings
        .actuator_name
        .as_deref()
        .is_none_or(str::is_empty)
    {
        warnings.push("No feeder actuator is configured.".to_owned());
    }
    warnings
}

impl Desktop {
    pub(super) fn show_feeders_panel(&mut self, ui: &mut egui::Ui, commands: &mut CommandQueue) {
        let mut select_config = false;
        {
            ui.heading("Feeders");
            ui.add_space(8.0);
            let Some(configuration) = self.session.configuration.as_ref() else {
                show_no_configuration(
                    ui,
                    self.session.config_directory.as_deref(),
                    &mut select_config,
                );
                if select_config {
                    commands.push(AppCommand::SelectConfiguration);
                }
                self.show_feeders_dialog(ui.ctx());
                return;
            };
            let (saved, load_error) = match feeder_values_file(configuration.machine_xml_path()) {
                Ok(values) => (values, None),
                Err(error) => (Vec::new(), Some(format!("{error:#}"))),
            };
            let total = saved.len();
            ui.label(format!("{total} saved feeder(s) in machine.xml"));
            if let Some(error) = &load_error {
                validation_warning(ui, error);
            }
            let query = if total > 0 {
                search_field(ui, &mut self.ui.panels, FEEDERS_KEY, "Filter feeders…")
            } else {
                String::new()
            };
            let all_rows: Vec<FeederRow> = saved.iter().map(feeder_row_from_values).collect();
            let rows: Vec<FeederRow> = all_rows
                .into_iter()
                .filter(|row| {
                    let part = row.part_id.as_deref().unwrap_or("");
                    let saved = row.saved_state.join(" ");
                    let fields = [
                        row.id.as_str(),
                        row.name.as_str(),
                        part,
                        row.class_name.as_deref().unwrap_or(""),
                        row.feed_options.as_deref().unwrap_or(""),
                        row.location.as_deref().unwrap_or(""),
                        saved.as_str(),
                    ];
                    matches_filter(&query, &fields)
                })
                .collect();
            let selected = self
                .ui
                .panels
                .selected(FEEDERS_KEY)
                .map(str::to_owned)
                .filter(|id| rows.iter().any(|row| &row.id == id))
                .or_else(|| rows.first().map(|row| row.id.clone()));
            let selected_values = selected
                .as_deref()
                .and_then(|id| saved.iter().find(|values| values.id == id));
            ui.horizontal_wrapped(|ui| {
                if ui.button("Add feeder…").clicked() {
                    set_feeder_dialog(
                        ui,
                        FeederDialog::Edit(Box::new(FeederDialogState::new_add())),
                    );
                }
                let edit =
                    ui.add_enabled(selected_values.is_some(), egui::Button::new("Edit feeder…"));
                if edit.clicked() {
                    if let Some(values) = selected_values {
                        set_feeder_dialog(
                            ui,
                            FeederDialog::Edit(Box::new(FeederDialogState::new_edit(values))),
                        );
                    }
                }
                let delete =
                    ui.add_enabled(selected.is_some(), egui::Button::new("Delete feeder…"));
                if delete.clicked() {
                    if let Some(id) = &selected {
                        set_feeder_dialog(
                            ui,
                            FeederDialog::Delete(FeederDeleteState::new(id.clone())),
                        );
                    }
                }
            });
            if !query.is_empty() {
                ui.small(format!("{} of {total} feeder(s) match", rows.len()));
            }
            if total == 0 {
                if load_error.is_none() {
                    ui.label(RichText::new("No feeders are saved in machine.xml.").color(MUTED));
                    ui.label(
                        RichText::new("Use Add feeder… to create a new feeder entry.")
                            .small()
                            .color(MUTED),
                    );
                }
            } else if rows.is_empty() {
                no_matches_note(ui);
            } else {
                let columns = [
                    TableColumn::remainder("Feeder ID"),
                    TableColumn::initial("Part", 60.0),
                    TableColumn::initial("Enabled", 44.0),
                    TableColumn::initial("Retries", 50.0),
                ];
                let table_height = table_max_height(ui);
                let clicked = text_table(
                    ui,
                    "feeders_table",
                    &columns,
                    &rows,
                    selected.as_deref(),
                    |row| row.id.clone(),
                    |row| {
                        vec![
                            row.id.clone(),
                            or_dash(row.part_id.as_deref()).to_owned(),
                            if row.enabled { "yes" } else { "no" }.to_owned(),
                            format!("{}/{}", row.feed_retries, row.pick_retries),
                        ]
                    },
                    table_height,
                );
                if let Some(key) = &clicked {
                    self.ui.panels.select(FEEDERS_KEY, key.clone());
                }
                let active = clicked.as_deref().or(selected.as_deref());
                ui.add_space(4.0);
                ui.label(RichText::new("Feeder details").strong());
                detail_area(ui, FEEDERS_KEY, |ui| {
                    let Some(row) = active.and_then(|id| rows.iter().find(|row| row.id == id))
                    else {
                        ui.label(
                            RichText::new("Select a feeder to inspect its details.").color(MUTED),
                        );
                        return;
                    };
                    let part_defined = row
                        .part_id
                        .as_deref()
                        .is_some_and(|id| configuration.part(id).is_some());
                    let part_status = match row.part_id.as_deref() {
                        None => "not assigned",
                        Some(_) if part_defined => "defined in parts.xml",
                        Some(_) => "missing from parts.xml",
                    };
                    let fields = vec![
                        ("Feeder ID", row.id.clone()),
                        (
                            "Name",
                            if row.name.is_empty() {
                                "-".to_owned()
                            } else {
                                row.name.clone()
                            },
                        ),
                        (
                            "Part ID",
                            row.part_id
                                .clone()
                                .filter(|part| !part.is_empty())
                                .unwrap_or_else(|| "-".to_owned()),
                        ),
                        ("Part status", part_status.to_owned()),
                        ("Enabled", if row.enabled { "yes" } else { "no" }.to_owned()),
                        ("Feed retries", row.feed_retries.to_string()),
                        ("Pick retries", row.pick_retries.to_string()),
                        ("Class/type", or_dash(row.class_name.as_deref()).to_owned()),
                        (
                            "Feed options",
                            or_dash(row.feed_options.as_deref()).to_owned(),
                        ),
                        ("Pick location", or_dash(row.location.as_deref()).to_owned()),
                        (
                            "Saved state",
                            if row.saved_state.is_empty() {
                                "none".to_owned()
                            } else {
                                row.saved_state.join("; ")
                            },
                        ),
                    ];
                    detail_form(ui, &row.id, &fields);
                    for warning in feeder_validation_messages(row.part_id.as_deref(), part_defined)
                    {
                        validation_warning(ui, &warning);
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "Use Edit feeder… or Delete feeder… above. Other machine.xml markup is preserved.",
                        )
                        .small()
                        .color(MUTED),
                    );
                });
            }
        }
        if select_config {
            commands.push(AppCommand::SelectConfiguration);
        }
        self.show_feeders_dialog(ui.ctx());
    }

    fn show_feeders_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = ctx.data(|data| data.get_temp::<FeederDialog>(feeder_dialog_id()))
        else {
            return;
        };
        let frame_key = egui::Id::new(FEEDERS_FRAME_KEY);
        let pass = ctx.cumulative_pass_nr();
        if ctx.data(|data| data.get_temp::<u64>(frame_key)) == Some(pass) {
            return;
        }
        ctx.data_mut(|data| data.insert_temp(frame_key, pass));
        let part_ids = self
            .session
            .configuration
            .as_ref()
            .map(|configuration| {
                let mut ids: Vec<String> = configuration.parts().keys().cloned().collect();
                ids.sort_unstable();
                ids
            })
            .unwrap_or_default();
        let title = dialog.title();
        let mut open = true;
        let mut submit = false;
        let mut cancel = false;
        egui::Window::new(title)
            .id(egui::Id::new(FEEDERS_WINDOW_KEY))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(false)
            .resizable(true)
            .default_size([660.0, 720.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(640.0);
                match &mut dialog {
                    FeederDialog::Edit(state) => {
                        let form_key = state
                            .original_id
                            .clone()
                            .unwrap_or_else(|| "new".to_owned());
                        ui.push_id(("feeder_dialog_form", form_key), |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(620.0)
                                .show(ui, |ui| {
                            egui::Grid::new("feeder_dialog_grid")
                                .num_columns(2)
                                .spacing([10.0, 6.0])
                                .show(ui, |ui| {
                                    ui.label("ID");
                                    if let Some(id) = &state.original_id {
                                        ui.label(RichText::new(id).strong());
                                    } else {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.id)
                                                .desired_width(340.0)
                                                .hint_text("Required unique feeder ID"),
                                        );
                                    }
                                    ui.end_row();
                                    dialog_text_row(
                                        ui,
                                        "Name",
                                        &mut state.name,
                                        "Optional display name",
                                    );
                                    ui.label("Class");
                                    if state.original_id.is_some() {
                                        ui.label(RichText::new(feeder_class_label(
                                            &state.class_name,
                                        ))
                                        .strong())
                                        .on_hover_text(&state.class_name);
                                    } else {
                                        let mut chosen: Option<&'static str> = None;
                                        egui::ComboBox::from_id_salt("feeder_class_pick")
                                            .selected_text(feeder_class_label(&state.class_name))
                                            .width(300.0)
                                            .show_ui(ui, |ui| {
                                                for (label, class) in FEEDER_CLASSES {
                                                    if ui
                                                        .selectable_label(
                                                            state.class_name == class,
                                                            label,
                                                        )
                                                        .clicked()
                                                    {
                                                        chosen = Some(class);
                                                    }
                                                }
                                            });
                                        if let Some(class) = chosen {
                                            if class != state.class_name {
                                                state.reset_class(class);
                                            }
                                        }
                                    }
                                    ui.end_row();
                                    ui.label("Part ID");
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.part_id)
                                                .desired_width(220.0)
                                                .hint_text("Part from parts.xml"),
                                        );
                                        egui::ComboBox::from_id_salt("feeder_part_pick")
                                            .selected_text("Choose…")
                                            .show_ui(ui, |ui| {
                                                for id in &part_ids {
                                                    if ui
                                                        .selectable_label(
                                                            state.part_id == *id,
                                                            id,
                                                        )
                                                        .clicked()
                                                    {
                                                        state.part_id = id.clone();
                                                    }
                                                }
                                            });
                                    });
                                    ui.end_row();
                                    ui.label("Enabled");
                                    ui.checkbox(&mut state.enabled, "Enabled");
                                    ui.end_row();
                                    dialog_text_row(
                                        ui,
                                        "Feed retries",
                                        &mut state.feed_retries,
                                        "",
                                    );
                                    dialog_text_row(
                                        ui,
                                        "Pick retries",
                                        &mut state.pick_retries,
                                        "",
                                    );
                                    ui.label("Feed options");
                                    egui::ComboBox::from_id_salt("feeder_feed_options")
                                        .selected_text(state.feed_options.as_str())
                                        .show_ui(ui, |ui| {
                                            for option in [
                                                FeedOptions::Normal,
                                                FeedOptions::SkipNext,
                                                FeedOptions::Disable,
                                            ] {
                                                ui.selectable_value(
                                                    &mut state.feed_options,
                                                    option,
                                                    option.as_str(),
                                                );
                                            }
                                        });
                                    ui.end_row();
                                    dialog_text_row(
                                        ui,
                                        "Feed count",
                                        &mut state.feed_count,
                                        "Optional saved count",
                                    );
                                    ui.label("Pick location");
                                    ui.checkbox(
                                        &mut state.location_present,
                                        "Use saved location",
                                    );
                                    ui.end_row();
                                    if state.location_present {
                                        dialog_text_row(
                                            ui,
                                            "Location X",
                                            &mut state.location_x,
                                            "",
                                        );
                                        dialog_text_row(
                                            ui,
                                            "Location Y",
                                            &mut state.location_y,
                                            "",
                                        );
                                        dialog_text_row(
                                            ui,
                                            "Location Z",
                                            &mut state.location_z,
                                            "",
                                        );
                                        dialog_text_row(
                                            ui,
                                            "Location rotation",
                                            &mut state.location_rotation,
                                            "",
                                        );
                                        ui.label("Location units");
                                        units_combo(
                                            ui,
                                            &mut state.location_units,
                                            "feeder_location_units",
                                        );
                                        ui.end_row();
                                    }
                                    ui.label(RichText::new("Type settings").strong());
                                    ui.label("");
                                    ui.end_row();
                                    match state.short_class() {
                                        "ReferenceAutoFeeder" => {
                                            dialog_text_row(
                                                ui,
                                                "Actuator name",
                                                &mut state.settings.actuator_name,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Actuator value",
                                                &mut state.settings.actuator_value,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Post-pick actuator",
                                                &mut state
                                                    .settings
                                                    .post_pick_actuator_name,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Post-pick value",
                                                &mut state
                                                    .settings
                                                    .post_pick_actuator_value,
                                                "",
                                            );
                                            optional_checkbox_row(
                                                ui,
                                                "Move before feed",
                                                &mut state.settings.move_before_feed,
                                                false,
                                            );
                                            optional_checkbox_row(
                                                ui,
                                                "Recycle support",
                                                &mut state.settings.recycle_support,
                                                false,
                                            );
                                        }
                                        "SchultzFeeder" | "SlotSchultzFeeder" => {
                                            dialog_text_row(
                                                ui,
                                                "Actuator name",
                                                &mut state.settings.actuator_name,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Actuator value",
                                                &mut state.settings.actuator_value,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Post-pick actuator",
                                                &mut state
                                                    .settings
                                                    .post_pick_actuator_name,
                                                "",
                                            );
                                        }
                                        "ReferenceStripFeeder" => {
                                            optional_checkbox_row(
                                                ui,
                                                "Vision",
                                                &mut state.settings.vision_enabled,
                                                true,
                                            );
                                            optional_checkbox_row(
                                                ui,
                                                "Standard EIA-481",
                                                &mut state.settings.standard_eia_481,
                                                true,
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Tape type",
                                                &mut state.settings.tape_type,
                                                "For example WhitePaper",
                                            );
                                            length_row(
                                                ui,
                                                "Part pitch",
                                                &mut state.settings.part_pitch,
                                                &mut state.settings.part_pitch_units,
                                                "feeder_part_pitch_units",
                                            );
                                            length_row(
                                                ui,
                                                "Tape width",
                                                &mut state.settings.tape_width,
                                                &mut state.settings.tape_width_units,
                                                "feeder_tape_width_units",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Reference hole",
                                                &mut state.settings.reference_hole_location,
                                                "feeder_reference_hole",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Last hole",
                                                &mut state.settings.last_hole_location,
                                                "feeder_last_hole",
                                            );
                                            length_form_row(
                                                ui,
                                                "Hole to part linear",
                                                &mut state.settings.reference_hole_to_part_linear,
                                                "feeder_hole_part_linear_units",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Max feed count",
                                                &mut state.settings.max_feed_count,
                                                "0 for unlimited",
                                            );
                                            length_form_row(
                                                ui,
                                                "Extrapolation",
                                                &mut state.settings.extrapolation_distance,
                                                "feeder_extrapolation_units",
                                            );
                                            length_form_row(
                                                ui,
                                                "Parallax diameter",
                                                &mut state.settings.parallax_diameter,
                                                "feeder_parallax_diameter_units",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Parallax angle",
                                                &mut state.settings.parallax_angle,
                                                "Degrees",
                                            );
                                        }
                                        "ReferencePushPullFeeder" => {
                                            dialog_text_row(
                                                ui,
                                                "Actuator name",
                                                &mut state.settings.actuator_name,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Peel-off actuator",
                                                &mut state.settings.peel_off_actuator_name,
                                                "",
                                            );
                                            combo_row(
                                                ui,
                                                "Calibration trigger",
                                                &mut state.settings.calibration_trigger,
                                                &[
                                                    "None",
                                                    "OnFirstUse",
                                                    "UntilConfident",
                                                    "OnEachTapeFeed",
                                                ],
                                                "feeder_calibration_trigger",
                                            );
                                            length_row(
                                                ui,
                                                "Part pitch",
                                                &mut state.settings.part_pitch,
                                                &mut state.settings.part_pitch_units,
                                                "feeder_part_pitch_units",
                                            );
                                            length_row(
                                                ui,
                                                "Feed pitch",
                                                &mut state.settings.feed_pitch,
                                                &mut state.settings.feed_pitch_units,
                                                "feeder_feed_pitch_units",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Feed multiplier",
                                                &mut state.settings.feed_multiplier,
                                                "",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Hole 1",
                                                &mut state.settings.hole1_location,
                                                "feeder_hole1",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Hole 2",
                                                &mut state.settings.hole2_location,
                                                "feeder_hole2",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Feed start",
                                                &mut state.settings.feed_start_location,
                                                "feeder_pp_start",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Feed mid 1",
                                                &mut state.settings.feed_mid1_location,
                                                "feeder_pp_mid1",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Feed mid 2",
                                                &mut state.settings.feed_mid2_location,
                                                "feeder_pp_mid2",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Feed mid 3",
                                                &mut state.settings.feed_mid3_location,
                                                "feeder_pp_mid3",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Feed end",
                                                &mut state.settings.feed_end_location,
                                                "feeder_pp_end",
                                            );
                                        }
                                        "ReferenceDragFeeder" | "ReferenceLeverFeeder" => {
                                            dialog_text_row(
                                                ui,
                                                "Actuator name",
                                                &mut state.settings.actuator_name,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Peel-off actuator",
                                                &mut state.settings.peel_off_actuator_name,
                                                "",
                                            );
                                            length_row(
                                                ui,
                                                "Part pitch",
                                                &mut state.settings.part_pitch,
                                                &mut state.settings.part_pitch_units,
                                                "feeder_part_pitch_units",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Feed speed",
                                                &mut state.settings.feed_speed,
                                                "Speed multiplier",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Feed start",
                                                &mut state.settings.feed_start_location,
                                                "feeder_drag_start",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Feed end",
                                                &mut state.settings.feed_end_location,
                                                "feeder_drag_end",
                                            );
                                            if state.short_class() == "ReferenceDragFeeder" {
                                                length_form_row(
                                                    ui,
                                                    "Backoff distance",
                                                    &mut state.settings.backoff_distance,
                                                    "feeder_backoff_units",
                                                );
                                            }
                                            optional_checkbox_row(
                                                ui,
                                                "Vision",
                                                &mut state.settings.drag_vision_enabled,
                                                false,
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Vision template image",
                                                &mut state.settings.vision_template_image_name,
                                                "Optional file name",
                                            );
                                        }
                                        "BlindsFeeder" => {
                                            optional_checkbox_row(
                                                ui,
                                                "Vision",
                                                &mut state.settings.vision_enabled,
                                                true,
                                            );
                                            optional_checkbox_row(
                                                ui,
                                                "Normalize",
                                                &mut state.settings.normalize,
                                                true,
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Feeder group",
                                                &mut state.settings.feeder_group_name,
                                                "Default",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Feeder number",
                                                &mut state.settings.feeder_no,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Feeders total",
                                                &mut state.settings.feeders_total,
                                                "",
                                            );
                                            combo_row(
                                                ui,
                                                "Cover type",
                                                &mut state.settings.cover_type,
                                                &["NoCover", "BlindsCover", "PushCover"],
                                                "feeder_cover_type",
                                            );
                                            combo_row(
                                                ui,
                                                "Cover actuation",
                                                &mut state.settings.cover_actuation,
                                                &[
                                                    "Manual",
                                                    "CheckOpen",
                                                    "OpenOnFirstUse",
                                                    "OpenOnJobStart",
                                                ],
                                                "feeder_cover_actuation",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Pocket count",
                                                &mut state.settings.pocket_count,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "First pocket",
                                                &mut state.settings.first_pocket,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Last pocket",
                                                &mut state.settings.last_pocket,
                                                "",
                                            );
                                            length_row(
                                                ui,
                                                "Pocket pitch",
                                                &mut state.settings.pocket_pitch,
                                                &mut state.settings.pocket_pitch_units,
                                                "feeder_pocket_pitch_units",
                                            );
                                            length_row(
                                                ui,
                                                "Pocket size",
                                                &mut state.settings.pocket_size,
                                                &mut state.settings.pocket_size_units,
                                                "feeder_pocket_size_units",
                                            );
                                            length_row(
                                                ui,
                                                "Feeder extent",
                                                &mut state.settings.feeder_extent,
                                                &mut state.settings.feeder_extent_units,
                                                "feeder_extent_units",
                                            );
                                            length_form_row(
                                                ui,
                                                "Tape length",
                                                &mut state.settings.tape_length,
                                                "feeder_tape_length_units",
                                            );
                                            length_form_row(
                                                ui,
                                                "Pocket centerline",
                                                &mut state.settings.pocket_centerline,
                                                "feeder_pocket_centerline_units",
                                            );
                                            length_form_row(
                                                ui,
                                                "Sprocket pitch",
                                                &mut state.settings.sprocket_pitch,
                                                "feeder_sprocket_pitch_units",
                                            );
                                            length_form_row(
                                                ui,
                                                "Edge open distance",
                                                &mut state.settings.edge_open_distance,
                                                "feeder_edge_open_units",
                                            );
                                            length_form_row(
                                                ui,
                                                "Edge closed distance",
                                                &mut state.settings.edge_closed_distance,
                                                "feeder_edge_closed_units",
                                            );
                                            length_form_row(
                                                ui,
                                                "Push Z offset",
                                                &mut state.settings.push_z_offset,
                                                "feeder_push_z_units",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Push speed",
                                                &mut state.settings.push_speed,
                                                "Speed multiplier",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Fiducial 1",
                                                &mut state.settings.fiducial1_location,
                                                "feeder_fiducial1",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Fiducial 2",
                                                &mut state.settings.fiducial2_location,
                                                "feeder_fiducial2",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Fiducial 3",
                                                &mut state.settings.fiducial3_location,
                                                "feeder_fiducial3",
                                            );
                                        }
                                        "RapidFeeder" => {
                                            dialog_text_row(
                                                ui,
                                                "Address",
                                                &mut state.settings.address,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Pitch",
                                                &mut state.settings.pitch,
                                                "",
                                            );
                                        }
                                        "ReferenceTrayFeeder" | "ReferenceRotatedTrayFeeder" => {
                                            dialog_text_row(
                                                ui,
                                                "Tray count X",
                                                &mut state.settings.tray_count_x,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Tray count Y",
                                                &mut state.settings.tray_count_y,
                                                "",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Tray offsets",
                                                &mut state.settings.tray_offsets,
                                                "feeder_tray_offsets",
                                            );
                                            if state.short_class() == "ReferenceRotatedTrayFeeder" {
                                                dialog_text_row(
                                                    ui,
                                                    "Component rotation in tray",
                                                    &mut state.settings.component_rotation_in_tray,
                                                    "Degrees",
                                                );
                                            }
                                        }
                                        "PhotonFeeder" => {
                                            dialog_text_row(
                                                ui,
                                                "Hardware ID",
                                                &mut state.settings.photon_hardware_id,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Part pitch",
                                                &mut state.settings.photon_part_pitch,
                                                "Whole millimeters",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Feeder offset",
                                                &mut state.settings.photon_offset,
                                                "feeder_photon_offset",
                                            );
                                            optional_checkbox_row(
                                                ui,
                                                "Move while feeding",
                                                &mut state.settings.move_while_feeding,
                                                true,
                                            );
                                        }
                                        "ReferenceHeapFeeder" => {
                                            dialog_text_row(
                                                ui,
                                                "Drop-box ID",
                                                &mut state.settings.heap_drop_box_id,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Box depth (mm)",
                                                &mut state.settings.heap_box_depth,
                                                "Negative depth",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Last feed depth (mm)",
                                                &mut state.settings.heap_last_feed_depth,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Required vacuum difference",
                                                &mut state.settings.heap_required_vacuum_difference,
                                                "",
                                            );
                                            dialog_text_row(
                                                ui,
                                                "Failed-feed cleanup count",
                                                &mut state.settings.heap_throw_away_failed_feeds,
                                                "",
                                            );
                                            optional_checkbox_row(
                                                ui,
                                                "Poke for parts",
                                                &mut state.settings.heap_poke_for_parts,
                                                false,
                                            );
                                            optional_location_row(
                                                ui,
                                                "Waypoint 1",
                                                &mut state.settings.way1_location,
                                                "feeder_heap_way1",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Waypoint 2",
                                                &mut state.settings.way2_location,
                                                "feeder_heap_way2",
                                            );
                                            optional_location_row(
                                                ui,
                                                "Waypoint 3",
                                                &mut state.settings.way3_location,
                                                "feeder_heap_way3",
                                            );
                                        }
                                        _ => {
                                            ui.label(
                                                RichText::new(
                                                    "Saved class-specific markup is preserved.",
                                                )
                                                .small()
                                                .color(MUTED),
                                            );
                                            ui.label("");
                                            ui.end_row();
                                        }
                                    }
                                });
                                });
                            if let Some(configuration) = self.session.configuration.as_ref() {
                                if let Ok(values) = parse_feeder_dialog(state) {
                                    ui.add_space(6.0);
                                    for warning in
                                        feeder_form_warnings(&values, configuration)
                                    {
                                        validation_warning(ui, &warning);
                                    }
                                }
                            }
                        });
                    }
                    FeederDialog::Delete(state) => {
                        ui.label(format!(
                            "Delete feeder {:?} from machine.xml?",
                            state.id
                        ));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "Only the feeder entry is removed. Parts.xml, jobs and other feeders stay unchanged. Slot-assigned feeders cannot be removed.",
                            )
                            .small()
                            .color(MUTED),
                        );
                    }
                }
                if let Some(error) = dialog.error() {
                    ui.add_space(6.0);
                    ui.colored_label(AMBER, wrap_value(error));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let submit_label = match &dialog {
                        FeederDialog::Edit(state) if state.original_id.is_some() => "Save",
                        FeederDialog::Edit(_) => "Add feeder",
                        FeederDialog::Delete(_) => "Delete feeder",
                    };
                    if ui.button(submit_label).clicked() {
                        submit = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel || !open {
            ctx.data_mut(|data| data.remove::<FeederDialog>(feeder_dialog_id()));
            return;
        }
        if submit {
            match self.apply_feeders_dialog(&mut dialog) {
                Ok(selection) => {
                    ctx.data_mut(|data| data.remove::<FeederDialog>(feeder_dialog_id()));
                    if let Some(id) = selection {
                        self.ui.panels.select(FEEDERS_KEY, id);
                    }
                }
                Err(error) => {
                    dialog.set_error(error);
                    ctx.data_mut(|data| data.insert_temp(feeder_dialog_id(), dialog));
                }
            }
        } else {
            ctx.data_mut(|data| data.insert_temp(feeder_dialog_id(), dialog));
        }
    }

    fn apply_feeders_dialog(
        &mut self,
        dialog: &mut FeederDialog,
    ) -> Result<Option<String>, String> {
        let directory = self
            .config_directory
            .clone()
            .ok_or_else(|| "No configuration folder is loaded.".to_owned())?;
        let machine_path = directory.join("machine.xml");
        let adding = matches!(dialog, FeederDialog::Edit(state) if state.original_id.is_none());
        let selection = apply_feeder_dialog_to_file(&machine_path, dialog)?;
        if adding && selection.is_some() {
            self.ui.panels.search_mut(FEEDERS_KEY).clear();
        }
        Ok(self.reload_after_feeder_edit(&directory, selection))
    }

    fn reload_after_feeder_edit(
        &mut self,
        directory: &Path,
        selection: Option<String>,
    ) -> Option<String> {
        match self.session.load_configuration(directory) {
            Ok(()) => selection,
            Err(error) => {
                self.session.error = Some(format!(
                    "Configuration was saved, but reloading {}\n{error:#}",
                    directory.display()
                ));
                None
            }
        }
    }
}

fn dialog_text_row(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    ui.label(label);
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(340.0)
            .hint_text(hint),
    );
    ui.end_row();
}

fn units_combo(ui: &mut egui::Ui, units_index: &mut usize, id: &str) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(feeder_unit_label(
            FEEDER_UNITS
                .get(*units_index)
                .copied()
                .unwrap_or(LengthUnit::Millimeters),
        ))
        .show_ui(ui, |ui| {
            for (index, unit) in FEEDER_UNITS.iter().enumerate() {
                ui.selectable_value(units_index, index, feeder_unit_label(*unit));
            }
        });
}

fn length_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    units_index: &mut usize,
    units_id: &str,
) {
    ui.label(label);
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(value).desired_width(120.0));
        units_combo(ui, units_index, units_id);
    });
    ui.end_row();
}

fn length_form_row(ui: &mut egui::Ui, label: &str, value: &mut LengthForm, units_id: &str) {
    length_row(ui, label, &mut value.value, &mut value.units, units_id);
}

fn optional_location_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut OptionalLocationForm,
    id_prefix: &str,
) {
    ui.label(label);
    ui.horizontal(|ui| {
        ui.checkbox(&mut value.present, "Set");
        if value.present {
            for (axis, field) in [
                ("X", &mut value.x),
                ("Y", &mut value.y),
                ("Z", &mut value.z),
                ("R", &mut value.rotation),
            ] {
                ui.label(axis);
                ui.add(egui::TextEdit::singleline(field).desired_width(46.0));
            }
            let units_id = format!("{id_prefix}_units");
            units_combo(ui, &mut value.units, &units_id);
        }
    });
    ui.end_row();
}

fn optional_checkbox_row(ui: &mut egui::Ui, label: &str, value: &mut Option<bool>, default: bool) {
    ui.label(label);
    let mut checked = value.unwrap_or(default);
    if ui.checkbox(&mut checked, "Enabled").changed() {
        *value = Some(checked);
    }
    ui.end_row();
}

fn combo_row(ui: &mut egui::Ui, label: &str, value: &mut String, options: &[&str], id: &str) {
    ui.label(label);
    let selected = if value.is_empty() {
        "(default)".to_owned()
    } else {
        value.clone()
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected)
        .show_ui(ui, |ui| {
            if ui.selectable_label(value.is_empty(), "(default)").clicked() {
                value.clear();
            }
            for option in options {
                if ui.selectable_label(value == option, *option).clicked() {
                    *value = (*option).to_owned();
                }
            }
        });
    ui.end_row();
}

fn feeder_validation_messages(part_id: Option<&str>, part_defined: bool) -> Vec<String> {
    match part_id {
        None => vec!["No part is assigned to this feeder.".to_owned()],
        Some(id) if !part_defined => {
            vec![format!("Part {id:?} is not defined in parts.xml.")]
        }
        Some(_) => Vec::new(),
    }
}

/// Configured enabled feeders sorted by feeder ID.
pub(super) fn sorted_configured_feeders(machine: &ConfigMachine) -> Vec<&ConfigFeeder> {
    let mut feeders: Vec<_> = machine.configured_feeders().iter().collect();
    feeders.sort_unstable_by(|left, right| left.configured_id().cmp(right.configured_id()));
    feeders
}

/// Read-only saved feeder details from `machine.xml` for display. The public
/// `ConfigFeeder` API only exposes identity and retry counters, so the desktop
/// panel reads tolerant class/location/feed-option details from the saved file
/// without changing the core configuration model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FeederDisplayDetail {
    pub(super) class_name: Option<String>,
    pub(super) feed_options: Option<String>,
    pub(super) location: Option<String>,
    pub(super) saved_state: Vec<String>,
}

pub(super) fn feeder_display_details(
    configuration: &Configuration,
) -> HashMap<String, FeederDisplayDetail> {
    let mut details = HashMap::new();
    let Ok(source) = fs::read_to_string(configuration.machine_xml_path()) else {
        return details;
    };
    let Ok(document) = roxmltree::Document::parse(&source) else {
        return details;
    };
    let Some(machine) = document
        .descendants()
        .find(|node| node.is_element() && node.has_tag_name("machine"))
    else {
        return details;
    };
    for wrapper in machine.children().filter(|node| {
        node.is_element() && (node.has_tag_name("feeders") || node.has_tag_name("feeder"))
    }) {
        let feeders: Vec<_> = if wrapper.has_tag_name("feeders") {
            wrapper
                .children()
                .filter(|node| node.is_element() && node.has_tag_name("feeder"))
                .collect()
        } else {
            vec![wrapper]
        };
        for feeder in feeders {
            let Some(id) = feeder
                .attribute("id")
                .map(str::trim)
                .filter(|id| !id.is_empty())
            else {
                continue;
            };
            if details.contains_key(id) {
                continue;
            }
            let class_name = feeder
                .attribute("class")
                .map(str::trim)
                .filter(|class| !class.is_empty())
                .map(|class| class.rsplit('.').next().unwrap_or(class).to_owned());
            let feed_options = feeder
                .attribute("feed-options")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            let location = feeder
                .children()
                .find(|node| node.is_element() && node.has_tag_name("location"))
                .map(format_saved_location_node);
            let mut saved_state = Vec::new();
            for attribute in [
                "actuator-name",
                "post-pick-actuator-name",
                "move-before-feed",
                "recycle-support",
                "feed-count",
                "max-feed-count",
                "feed-retry-count",
                "pick-retry-count",
                "tape-type",
            ] {
                if let Some(value) = feeder
                    .attribute(attribute)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    saved_state.push(format!("{attribute} {value}"));
                }
            }
            for child in feeder.children().filter(|node| node.is_element()) {
                let name = child.tag_name().name();
                if !matches!(name, "part-pitch" | "feed-speed" | "part-pitch-mm") {
                    continue;
                }
                let value = child
                    .attribute("value")
                    .or_else(|| child.text())
                    .map(str::trim);
                if let Some(value) = value.filter(|value| !value.is_empty()) {
                    let units = child.attribute("units").map(str::trim);
                    saved_state.push(match units.filter(|units| !units.is_empty()) {
                        Some(units) => format!("{name} {value} {units}"),
                        None => format!("{name} {value}"),
                    });
                }
            }
            details.insert(
                id.to_owned(),
                FeederDisplayDetail {
                    class_name,
                    feed_options,
                    location,
                    saved_state,
                },
            );
        }
    }
    details
}

pub(super) fn format_saved_location_node(node: roxmltree::Node<'_, '_>) -> String {
    let units = node.attribute("units").unwrap_or("?");
    let coordinate = |name: &str| node.attribute(name).unwrap_or("?");
    format!(
        "x {} y {} z {} rotation {} ({units})",
        coordinate("x"),
        coordinate("y"),
        coordinate("z"),
        coordinate("rotation")
    )
}

/// Enabled feeders as `(feeder_id, part_id)`, sorted by feeder ID.
#[cfg(test)]
pub(super) fn sorted_feeders(configuration: &Configuration) -> Vec<(&str, &str)> {
    let mut feeders: Vec<_> = configuration
        .feeder_ids()
        .map(|(part_id, feeder_id)| (feeder_id, part_id))
        .collect();
    feeders.sort_unstable_by(|left, right| left.0.cmp(right.0));
    feeders
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest")
    }

    fn copied_fixture() -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        for file in ["machine.xml", "parts.xml", "packages.xml"] {
            fs::copy(fixture_dir().join(file), directory.path().join(file)).unwrap();
        }
        directory
    }

    #[test]
    fn feeder_validation_flags_missing_part_assignments() {
        let missing = feeder_validation_messages(Some("MISSING"), false);
        assert_eq!(missing.len(), 1);
        assert!(missing[0].contains("MISSING"));
        assert_eq!(feeder_validation_messages(None, false).len(), 1);
        assert!(feeder_validation_messages(Some("R0805"), true).is_empty());
    }

    #[test]
    fn feeder_dialog_parses_common_and_class_specific_values() {
        let mut state = FeederDialogState::new_add_for_class("ReferenceStripFeeder");
        state.id = "  NEW-FEEDER ".to_owned();
        state.name = " New strip ".to_owned();
        state.part_id = " R0805-1K ".to_owned();
        state.feed_retries = "4".to_owned();
        state.pick_retries = "2".to_owned();
        state.feed_options = FeedOptions::SkipNext;
        state.feed_count = "3".to_owned();
        state.location_present = true;
        state.location_x = "12.5".to_owned();
        state.location_y = "7.25".to_owned();
        state.location_z = "-3.0".to_owned();
        state.location_rotation = "90".to_owned();
        state.location_units = feeder_unit_index(LengthUnit::Millimeters);
        state.settings.tape_type = " BlackPaper ".to_owned();
        state.settings.part_pitch = "2".to_owned();
        state.settings.part_pitch_units = feeder_unit_index(LengthUnit::Millimeters);
        let values = parse_feeder_dialog(&state).unwrap();
        assert_eq!(values.id, "NEW-FEEDER");
        assert_eq!(values.name.as_deref(), Some("New strip"));
        assert_eq!(values.class_short_name(), "ReferenceStripFeeder");
        assert_eq!(values.part_id.as_deref(), Some("R0805-1K"));
        assert_eq!(values.feed_retry_count, 4);
        assert_eq!(values.pick_retry_count, 2);
        assert_eq!(values.feed_options, FeedOptions::SkipNext);
        assert_eq!(values.feed_count, Some(3));
        let location = values.location.unwrap();
        assert_eq!(
            (location.x, location.y, location.z, location.rotation),
            (12.5, 7.25, -3.0, 90.0)
        );
        assert_eq!(values.settings.tape_type.as_deref(), Some("BlackPaper"));
        assert_eq!(
            values.settings.part_pitch.unwrap(),
            Length::new(2.0, LengthUnit::Millimeters)
        );

        let mut edit = FeederDialogState::new_edit(&values);
        edit.id = "IGNORED".to_owned();
        assert_eq!(parse_feeder_dialog(&edit).unwrap().id, "NEW-FEEDER");

        let mut invalid = state.clone();
        invalid.id.clear();
        assert!(parse_feeder_dialog(&invalid).unwrap_err().contains("ID"));
        invalid = state.clone();
        invalid.feed_retries = "-1".to_owned();
        assert!(parse_feeder_dialog(&invalid).unwrap_err().contains("retry"));
        invalid = state.clone();
        invalid.location_x = "NaN".to_owned();
        assert!(
            parse_feeder_dialog(&invalid)
                .unwrap_err()
                .contains("finite")
        );
        invalid = state.clone();
        invalid.name = "bad\u{7}name".to_owned();
        assert!(
            parse_feeder_dialog(&invalid)
                .unwrap_err()
                .contains("control character")
        );
        invalid = state.clone();
        invalid.part_id = String::new();
        let values = parse_feeder_dialog(&invalid).unwrap();
        assert_eq!(values.part_id, None);
        assert!(
            feeder_form_warnings(&values, &Configuration::load(fixture_dir()).unwrap())
                .iter()
                .any(|warning| warning.contains("No part"))
        );
    }

    #[test]
    fn feeder_dialog_parses_extended_class_specific_fields() {
        let location = |x: f64, y: f64, z: f64, rotation: f64| FeederLocation {
            units: LengthUnit::Millimeters,
            x,
            y,
            z,
            rotation,
        };

        let mut strip = FeederDialogState::new_add_for_class("ReferenceStripFeeder");
        strip.id = "UI-STRIP".to_owned();
        strip.settings.reference_hole_location =
            OptionalLocationForm::from_location(location(10.0, 20.0, -5.0, 0.0));
        strip.settings.last_hole_location =
            OptionalLocationForm::from_location(location(10.0, 0.0, -5.0, 0.0));
        strip.settings.reference_hole_to_part_linear.value = "2.5".to_owned();
        strip.settings.max_feed_count = "40".to_owned();
        strip.settings.extrapolation_distance.value = "5".to_owned();
        strip.settings.parallax_diameter.value = "1.5".to_owned();
        strip.settings.parallax_angle = "12".to_owned();
        strip.settings.standard_eia_481 = Some(false);
        let values = parse_feeder_dialog(&strip).unwrap();
        assert_eq!(values.settings.reference_hole_location.unwrap().y, 20.0);
        assert_eq!(values.settings.last_hole_location.unwrap().y, 0.0);
        assert_eq!(
            values.settings.reference_hole_to_part_linear.unwrap(),
            Length::new(2.5, LengthUnit::Millimeters)
        );
        assert_eq!(values.settings.max_feed_count, Some(40));
        assert_eq!(values.settings.parallax_angle, Some(12.0));
        assert_eq!(values.settings.standard_eia_481, Some(false));

        let mut push_pull = FeederDialogState::new_add_for_class("ReferencePushPullFeeder");
        push_pull.id = "UI-PP".to_owned();
        push_pull.settings.peel_off_actuator_name = "Peel".to_owned();
        push_pull.settings.calibration_trigger = "None".to_owned();
        push_pull.settings.feed_start_location =
            OptionalLocationForm::from_location(location(10.0, 20.0, -3.0, 0.0));
        push_pull.settings.feed_mid2_location =
            OptionalLocationForm::from_location(location(15.0, 21.0, -3.0, 0.0));
        push_pull.settings.feed_end_location =
            OptionalLocationForm::from_location(location(18.0, 20.0, -3.0, 0.0));
        push_pull.settings.hole2_location =
            OptionalLocationForm::from_location(location(1.0, 5.0, -3.0, 0.0));
        let values = parse_feeder_dialog(&push_pull).unwrap();
        assert_eq!(
            values.settings.peel_off_actuator_name.as_deref(),
            Some("Peel")
        );
        assert_eq!(values.settings.calibration_trigger.as_deref(), Some("None"));
        assert_eq!(values.settings.feed_start_location.unwrap().x, 10.0);
        assert_eq!(values.settings.feed_mid2_location.unwrap().x, 15.0);
        assert_eq!(values.settings.feed_end_location.unwrap().x, 18.0);
        assert_eq!(values.settings.hole2_location.unwrap().y, 5.0);

        let mut drag = FeederDialogState::new_add_for_class("ReferenceDragFeeder");
        drag.id = "UI-DRAG".to_owned();
        drag.settings.actuator_name = "Advance".to_owned();
        drag.settings.peel_off_actuator_name = "Peel".to_owned();
        drag.settings.feed_speed = "1.5".to_owned();
        drag.settings.backoff_distance.value = "1".to_owned();
        drag.settings.feed_start_location =
            OptionalLocationForm::from_location(location(10.0, 20.0, -10.0, 0.0));
        drag.settings.feed_end_location =
            OptionalLocationForm::from_location(location(14.0, 20.0, -10.0, 0.0));
        drag.settings.drag_vision_enabled = Some(true);
        drag.settings.vision_template_image_name = "tmpl.png".to_owned();
        let values = parse_feeder_dialog(&drag).unwrap();
        assert_eq!(values.settings.actuator_name.as_deref(), Some("Advance"));
        assert_eq!(
            values.settings.peel_off_actuator_name.as_deref(),
            Some("Peel")
        );
        assert_eq!(values.settings.feed_speed, Some(1.5));
        assert_eq!(
            values.settings.backoff_distance.unwrap(),
            Length::new(1.0, LengthUnit::Millimeters)
        );
        assert_eq!(values.settings.feed_start_location.unwrap().x, 10.0);
        assert_eq!(values.settings.feed_end_location.unwrap().x, 14.0);
        assert_eq!(values.settings.drag_vision_enabled, Some(true));
        assert_eq!(
            values.settings.vision_template_image_name.as_deref(),
            Some("tmpl.png")
        );
        let mut lever = drag.clone();
        lever.class_name = "org.openpnp.machine.reference.feeder.ReferenceLeverFeeder".to_owned();
        lever.settings.backoff_distance.value = "9".to_owned();
        let lever_values = parse_feeder_dialog(&lever).unwrap();
        assert_eq!(lever_values.settings.feed_start_location.unwrap().x, 10.0);
        assert_eq!(lever_values.settings.backoff_distance, None);

        let mut blinds = FeederDialogState::new_add_for_class("BlindsFeeder");
        blinds.id = "UI-BLINDS".to_owned();
        blinds.settings.feeder_group_name = "Array".to_owned();
        blinds.settings.feeder_no = "1".to_owned();
        blinds.settings.feeders_total = "2".to_owned();
        blinds.settings.pocket_centerline.value = "1".to_owned();
        blinds.settings.tape_length.value = "40".to_owned();
        blinds.settings.sprocket_pitch.value = "4".to_owned();
        blinds.settings.edge_open_distance.value = "3".to_owned();
        blinds.settings.edge_closed_distance.value = "2.5".to_owned();
        blinds.settings.push_z_offset.value = "0.5".to_owned();
        blinds.settings.push_speed = "0.2".to_owned();
        blinds.settings.fiducial2_location =
            OptionalLocationForm::from_location(location(4.0, 0.0, -3.0, 0.0));
        blinds.settings.normalize = Some(false);
        let values = parse_feeder_dialog(&blinds).unwrap();
        assert_eq!(values.settings.feeder_group_name.as_deref(), Some("Array"));
        assert_eq!(values.settings.feeder_no, Some(1));
        assert_eq!(values.settings.feeders_total, Some(2));
        assert_eq!(
            values.settings.pocket_centerline.unwrap(),
            Length::new(1.0, LengthUnit::Millimeters)
        );
        assert_eq!(
            values.settings.tape_length.unwrap(),
            Length::new(40.0, LengthUnit::Millimeters)
        );
        assert_eq!(
            values.settings.sprocket_pitch.unwrap(),
            Length::new(4.0, LengthUnit::Millimeters)
        );
        assert_eq!(
            values.settings.edge_open_distance.unwrap(),
            Length::new(3.0, LengthUnit::Millimeters)
        );
        assert_eq!(
            values.settings.push_z_offset.unwrap(),
            Length::new(0.5, LengthUnit::Millimeters)
        );
        assert_eq!(values.settings.push_speed, Some(0.2));
        assert_eq!(values.settings.fiducial2_location.unwrap().x, 4.0);
        assert_eq!(values.settings.normalize, Some(false));

        let mut tray = FeederDialogState::new_add_for_class("ReferenceTrayFeeder");
        tray.id = "UI-TRAY".to_owned();
        tray.settings.tray_offsets =
            OptionalLocationForm::from_location(location(10.0, 0.0, 0.0, 0.0));
        let values = parse_feeder_dialog(&tray).unwrap();
        assert_eq!(values.settings.tray_offsets.unwrap().x, 10.0);
        let mut rotated = FeederDialogState::new_add_for_class("ReferenceRotatedTrayFeeder");
        rotated.id = "UI-ROT".to_owned();
        rotated.settings.component_rotation_in_tray = "45".to_owned();
        rotated.settings.tray_offsets = tray.settings.tray_offsets.clone();
        let values = parse_feeder_dialog(&rotated).unwrap();
        assert_eq!(values.settings.component_rotation_in_tray, Some(45.0));
        assert_eq!(values.settings.tray_offsets.unwrap().x, 10.0);

        let mut photon = FeederDialogState::new_add_for_class("PhotonFeeder");
        photon.id = "UI-PH".to_owned();
        photon.settings.photon_hardware_id = " AABBCCDD ".to_owned();
        photon.settings.photon_part_pitch = "8".to_owned();
        photon.settings.move_while_feeding = Some(false);
        photon.settings.photon_offset =
            OptionalLocationForm::from_location(location(1.0, 1.0, 0.0, 45.0));
        let values = parse_feeder_dialog(&photon).unwrap();
        assert_eq!(
            values.settings.photon_hardware_id.as_deref(),
            Some("AABBCCDD")
        );
        assert_eq!(values.settings.photon_part_pitch, Some(8));
        assert_eq!(values.settings.move_while_feeding, Some(false));
        assert_eq!(values.settings.photon_offset.unwrap().rotation, 45.0);

        let mut heap = FeederDialogState::new_add_for_class("ReferenceHeapFeeder");
        heap.id = "UI-HEAP".to_owned();
        heap.settings.heap_drop_box_id = "BOX".to_owned();
        heap.settings.heap_box_depth = "-18.5".to_owned();
        heap.settings.heap_last_feed_depth = "2.25".to_owned();
        heap.settings.heap_required_vacuum_difference = "80".to_owned();
        heap.settings.heap_throw_away_failed_feeds = "4".to_owned();
        heap.settings.heap_poke_for_parts = Some(true);
        heap.settings.way1_location =
            OptionalLocationForm::from_location(location(4.0, 5.0, 0.0, 0.0));
        heap.settings.way3_location =
            OptionalLocationForm::from_location(location(8.0, 9.0, 0.0, 0.0));
        let values = parse_feeder_dialog(&heap).unwrap();
        assert_eq!(values.settings.heap_drop_box_id.as_deref(), Some("BOX"));
        assert_eq!(values.settings.heap_box_depth, Some(-18.5));
        assert_eq!(values.settings.heap_last_feed_depth, Some(2.25));
        assert_eq!(values.settings.heap_required_vacuum_difference, Some(80));
        assert_eq!(values.settings.heap_throw_away_failed_feeds, Some(4));
        assert_eq!(values.settings.heap_poke_for_parts, Some(true));
        assert_eq!(values.settings.way1_location.unwrap().x, 4.0);
        assert_eq!(values.settings.way3_location.unwrap().y, 9.0);
    }

    #[test]
    fn feeder_dialog_adds_edits_and_deletes_drag_feeder_on_copied_config() {
        let directory = copied_fixture();
        let machine = directory.path().join("machine.xml");
        let source_before = fs::read_to_string(&machine).unwrap();
        let untouched = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" version="1.1" id="f0201-1k""#;
        assert!(source_before.contains(untouched));
        let mut state = FeederDialogState::new_add_for_class("ReferenceDragFeeder");
        state.id = "UI-DRAG".to_owned();
        state.part_id = "R0805-1K".to_owned();
        state.feed_retries = "4".to_owned();
        state.pick_retries = "2".to_owned();
        state.feed_count = "1".to_owned();
        state.location_present = true;
        state.location_x = "30".to_owned();
        state.location_y = "35".to_owned();
        state.location_z = "-11".to_owned();
        state.location_rotation = "0".to_owned();
        state.settings.actuator_name = "Advance".to_owned();
        state.settings.peel_off_actuator_name = "Peel".to_owned();
        state.settings.feed_speed = "1.5".to_owned();
        state.settings.backoff_distance.value = "1".to_owned();
        state.settings.feed_start_location = OptionalLocationForm::from_location(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 10.0,
            y: 20.0,
            z: -10.0,
            rotation: 0.0,
        });
        state.settings.feed_end_location = OptionalLocationForm::from_location(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 14.0,
            y: 20.0,
            z: -10.0,
            rotation: 0.0,
        });
        state.settings.drag_vision_enabled = Some(false);
        state.settings.vision_template_image_name = "tmpl.png".to_owned();
        let mut dialog = FeederDialog::Edit(Box::new(state));
        let selection = apply_feeder_dialog_to_file(&machine, &mut dialog).unwrap();
        assert_eq!(selection.as_deref(), Some("UI-DRAG"));
        let saved = feeder_values_file(&machine).unwrap();
        let values = saved.iter().find(|values| values.id == "UI-DRAG").unwrap();
        assert_eq!(values.settings.actuator_name.as_deref(), Some("Advance"));
        assert_eq!(
            values.settings.peel_off_actuator_name.as_deref(),
            Some("Peel")
        );
        assert_eq!(values.settings.feed_speed, Some(1.5));
        assert_eq!(values.settings.feed_start_location.unwrap().x, 10.0);
        assert_eq!(values.settings.feed_end_location.unwrap().x, 14.0);
        assert_eq!(values.settings.drag_vision_enabled, Some(false));
        assert_eq!(
            values.settings.vision_template_image_name.as_deref(),
            Some("tmpl.png")
        );
        assert_eq!(
            values.settings.backoff_distance.unwrap(),
            Length::new(1.0, LengthUnit::Millimeters)
        );
        let updated = fs::read_to_string(&machine).unwrap();
        assert!(updated.contains(untouched));
        assert!(updated.contains(
            r#"<feed-start-location units="Millimeters" x="10" y="20" z="-10" rotation="0.0"/>"#
        ));
        assert!(updated.contains(r#"<vision enabled="false" template-image-name="tmpl.png"/>"#));

        let mut edit = FeederDialogState::new_edit(values);
        edit.settings.feed_speed = "2".to_owned();
        edit.settings.backoff_distance.value = "2".to_owned();
        let mut dialog = FeederDialog::Edit(Box::new(edit));
        apply_feeder_dialog_to_file(&machine, &mut dialog).unwrap();
        let saved = feeder_values_file(&machine)
            .unwrap()
            .into_iter()
            .find(|values| values.id == "UI-DRAG")
            .unwrap();
        assert_eq!(saved.settings.feed_speed, Some(2.0));
        assert_eq!(
            saved.settings.backoff_distance.unwrap(),
            Length::new(2.0, LengthUnit::Millimeters)
        );
        assert!(fs::read_to_string(&machine).unwrap().contains(untouched));

        let mut delete = FeederDialog::Delete(FeederDeleteState::new("UI-DRAG"));
        apply_feeder_dialog_to_file(&machine, &mut delete).unwrap();
        let final_xml = fs::read_to_string(&machine).unwrap();
        assert!(!final_xml.contains("UI-DRAG"));
        assert!(final_xml.contains(untouched));
    }

    #[test]
    fn feeder_dialog_adds_edits_and_deletes_on_copied_config() {
        let directory = copied_fixture();
        let machine = directory.path().join("machine.xml");
        let parts_before = fs::read(directory.path().join("parts.xml")).unwrap();
        let packages_before = fs::read(directory.path().join("packages.xml")).unwrap();
        let source_before = fs::read_to_string(&machine).unwrap();
        let untouched = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" version="1.1" id="f0201-1k""#;
        assert!(source_before.contains(untouched));

        let mut state = FeederDialogState::new_add_for_class("ReferenceStripFeeder");
        state.id = "UI-FEEDER".to_owned();
        state.name = "UI strip".to_owned();
        state.part_id = "R0805-1K".to_owned();
        state.feed_count = "0".to_owned();
        state.settings.tape_type = "WhitePaper".to_owned();
        state.settings.part_pitch = "4".to_owned();
        state.settings.tape_width = "8".to_owned();
        state.location_x = "25".to_owned();
        state.location_y = "30".to_owned();
        state.location_z = "-5".to_owned();
        state.error = None;
        let mut dialog = FeederDialog::Edit(Box::new(state));
        let selection = apply_feeder_dialog_to_file(&machine, &mut dialog).unwrap();
        assert_eq!(selection.as_deref(), Some("UI-FEEDER"));
        let configuration = Configuration::load(directory.path()).unwrap();
        assert!(
            configuration
                .feeder_ids()
                .any(|(part, feeder)| part == "R0805-1K" && feeder == "UI-FEEDER")
        );
        let updated = fs::read_to_string(&machine).unwrap();
        assert!(updated.contains(untouched));
        assert!(updated.contains(r#"id="UI-FEEDER""#));
        assert_eq!(
            fs::read(directory.path().join("parts.xml")).unwrap(),
            parts_before
        );
        assert_eq!(
            fs::read(directory.path().join("packages.xml")).unwrap(),
            packages_before
        );

        let saved = feeder_values_file(&machine).unwrap();
        let values = saved
            .iter()
            .find(|values| values.id == "UI-FEEDER")
            .unwrap();
        let mut edit = FeederDialogState::new_edit(values);
        edit.name = "Edited UI strip".to_owned();
        edit.enabled = false;
        edit.feed_retries = "5".to_owned();
        edit.settings.tape_type = "BlackPaper".to_owned();
        edit.settings.part_pitch = "2".to_owned();
        edit.location_z = "-4".to_owned();
        edit.error = None;
        let mut dialog = FeederDialog::Edit(Box::new(edit));
        apply_feeder_dialog_to_file(&machine, &mut dialog).unwrap();
        let updated = fs::read_to_string(&machine).unwrap();
        assert!(updated.contains(r#"name="Edited UI strip""#));
        assert!(updated.contains(untouched));
        let values = feeder_values_file(&machine)
            .unwrap()
            .into_iter()
            .find(|values| values.id == "UI-FEEDER")
            .unwrap();
        assert!(!values.enabled);
        assert_eq!(values.feed_retry_count, 5);
        assert_eq!(values.settings.tape_type.as_deref(), Some("BlackPaper"));
        assert_eq!(
            values.settings.part_pitch.unwrap(),
            Length::new(2.0, LengthUnit::Millimeters)
        );
        assert_eq!(values.location.unwrap().z, -4.0);
        let configuration = Configuration::load(directory.path()).unwrap();
        assert!(
            !configuration
                .feeder_ids()
                .any(|(_, feeder)| feeder == "UI-FEEDER")
        );

        let mut delete = FeederDialog::Delete(FeederDeleteState::new("UI-FEEDER"));
        apply_feeder_dialog_to_file(&machine, &mut delete).unwrap();
        let final_xml = fs::read_to_string(&machine).unwrap();
        assert!(!final_xml.contains("UI-FEEDER"));
        assert!(final_xml.contains(untouched));
        assert_eq!(
            fs::read(directory.path().join("parts.xml")).unwrap(),
            parts_before
        );
        assert_eq!(
            fs::read(directory.path().join("packages.xml")).unwrap(),
            packages_before
        );
        assert!(
            Configuration::load(directory.path())
                .unwrap()
                .part("R0805-1K")
                .is_some()
        );
        let leftovers: Vec<_> = fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".openpnp-config-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
    }
}
