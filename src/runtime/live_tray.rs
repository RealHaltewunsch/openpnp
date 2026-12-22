//! Persist confirmed picks from indexed feeders in the original machine configuration.

use std::{
    fs,
    io::Write,
    ops::Range,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use roxmltree::Document;

use crate::{
    feeder::{FeedOptions, Feeder, auto_feeder_feed_options},
    model::ReferenceNozzle,
    xml::{self, Element},
};

pub(super) struct TrayCursors {
    path: PathBuf,
    target: PathBuf,
    source: String,
}

impl TrayCursors {
    pub(super) fn load(path: &Path) -> Result<Self> {
        let target = path
            .canonicalize()
            .with_context(|| format!("resolving {}", path.display()))?;
        let source =
            fs::read_to_string(&target).with_context(|| format!("reading {}", target.display()))?;
        Ok(Self {
            path: path.to_owned(),
            target,
            source,
        })
    }

    pub(super) fn ensure_unchanged(&self) -> Result<()> {
        ensure!(
            self.path.canonicalize()? == self.target
                && fs::read_to_string(&self.target)? == self.source,
            "{} changed since live job preflight",
            self.path.display()
        );
        Ok(())
    }

    /// The caller holds the machine reservation and has confirmed the pick.
    pub(super) fn confirm_pick(&mut self, feeder_id: &str, pocket: u64) -> Result<()> {
        self.persist_pick(feeder_id, pocket, false)
    }

    /// The caller has also observed the strip by camera for this pick.
    pub(super) fn confirm_observed_pick(&mut self, feeder_id: &str, pocket: u64) -> Result<()> {
        self.persist_pick(feeder_id, pocket, true)
    }

    fn persist_pick(&mut self, feeder_id: &str, pocket: u64, observed: bool) -> Result<()> {
        self.ensure_unchanged()?;
        let updated = update_cursor(&self.source, feeder_id, pocket, observed)
            .with_context(|| format!("recording confirmed pick from feeder {feeder_id}"))?;
        self.persist_xml(updated)
    }

    /// Keep a disabled feeder disabled and consume a preloaded part once its pick is confirmed.
    pub(super) fn confirm_skipped_auto_pick(&mut self, feeder_id: &str) -> Result<()> {
        self.ensure_unchanged()?;
        let doc = Document::parse(&self.source).context("parsing machine XML")?;
        let machine =
            xml::child(doc.root_element(), "machine").context("missing machine definition")?;
        let feeder = super::actuator::unique(machine, "feeders", "id", feeder_id)?;
        let option = auto_feeder_feed_options(feeder, feeder_id)?;
        if option == FeedOptions::Disable {
            return Ok(());
        }
        ensure!(
            option == FeedOptions::SkipNext,
            "expected a pending SkipNext for feeder {feeder_id}"
        );
        let mut edits = Vec::new();
        edit_attributes(feeder, [("feed-options", "Normal".to_owned())], &mut edits)?;
        let mut updated = self.source.clone();
        for (range, value) in edits.into_iter().rev() {
            updated.replace_range(range, &value);
        }
        self.persist_xml(updated)
    }

    /// The caller holds the machine reservation and has confirmed the tip change.
    pub(super) fn confirm_tip_change(
        &mut self,
        nozzle_id: &str,
        tip_id: Option<&str>,
    ) -> Result<()> {
        self.ensure_unchanged()?;
        let updated = match tip_id {
            Some(tip_id) => {
                super::tip_change::update_saved_nozzle_tip(&self.source, nozzle_id, tip_id, false)
            }
            None => {
                let tip_id = saved_nozzle_tip(&self.source, nozzle_id)?;
                super::tip_change::update_saved_nozzle_tip(&self.source, nozzle_id, &tip_id, true)
            }
        }
        .with_context(|| format!("recording confirmed tip change on nozzle {nozzle_id}"))?;
        self.persist_xml(updated)
    }

    pub(super) fn persist_xml(&mut self, updated: String) -> Result<()> {
        let directory = self.target.parent().context("missing machine directory")?;
        let mut temp = tempfile::Builder::new()
            .prefix(".openpnp-machine-")
            .tempfile_in(directory)?;
        temp.write_all(updated.as_bytes())
            .context("writing machine XML")?;
        temp.as_file()
            .set_permissions(fs::metadata(&self.target)?.permissions())?;
        temp.as_file().sync_all().context("syncing machine XML")?;
        self.ensure_unchanged()?;
        temp.persist(&self.target)
            .with_context(|| format!("replacing {}", self.target.display()))?;
        #[cfg(unix)]
        fs::File::open(directory)?
            .sync_all()
            .context("syncing machine directory")?;
        self.source = updated;
        Ok(())
    }
}

fn saved_nozzle_tip(source: &str, nozzle_id: &str) -> Result<String> {
    let doc = Document::parse(source).context("parsing machine XML")?;
    let machine = xml::child(doc.root_element(), "machine").context("missing machine")?;
    let head = xml::elements(machine, "heads")
        .next()
        .context("missing default head")?;
    let nozzle_node = xml::elements(head, "nozzles")
        .find(|nozzle| nozzle.attribute("id") == Some(nozzle_id))
        .with_context(|| format!("missing nozzle {nozzle_id}"))?;
    let nozzle = ReferenceNozzle::parse_for_head(nozzle_node, None)?;
    nozzle
        .current_nozzle_tip_id
        .filter(|tip| !tip.is_empty())
        .context("cannot unload a nozzle without a saved tip")
}

fn update_cursor(source: &str, feeder_id: &str, pocket: u64, observed: bool) -> Result<String> {
    let doc = Document::parse(source).context("parsing machine XML")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "expected <openpnp-machine>"
    );
    let machine = xml::child(root, "machine").context("missing machine definition")?;
    let mut feeders =
        xml::elements(machine, "feeders").filter(|node| node.attribute("id") == Some(feeder_id));
    let feeder = feeders.next().context("missing feeder")?;
    ensure!(feeders.next().is_none(), "duplicate feeder ID");
    let parsed = Feeder::parse(feeder, feeder_id)?;
    let pockets = if observed {
        ensure!(
            parsed.requires_live_vision(),
            "observed pick requires a vision-enabled strip feeder"
        );
        parsed.live_pockets_with_vision(true)?
    } else {
        parsed.live_pockets()?
    };
    let (previous, capacity) = pockets.context("feeder does not have a supported live cursor")?;
    let option = parsed.feed_options();
    // PushPull returns immediately on SkipNext/Disable even at feed count zero.
    // A standard tray with SkipNext or Disable keeps the current pocket after
    // the first feed, matching Java ReferenceTrayFeeder.feed().
    let push_pull = parsed.push_pull().is_some();
    let hold_pocket = if push_pull {
        option != FeedOptions::Normal
    } else {
        option != FeedOptions::Normal && previous > 0
    };
    let expected = if hold_pocket {
        previous
    } else {
        previous.checked_add(1).context("feed count overflow")?
    };
    ensure!(
        pocket == expected && pocket <= capacity,
        "expected the next pocket after {previous} within capacity {capacity}, got {pocket}"
    );
    let mut edits = Vec::new();
    let mut attributes = vec![("feed-count", pocket.to_string())];
    if option == FeedOptions::SkipNext {
        attributes.push(("feed-options", FeedOptions::Normal.as_str().to_owned()));
    }
    if parsed.is_rotated_tray() {
        if let Some(migration) = parsed.legacy_tray_rotation() {
            // Apply the same migration Java performs on load. The modeled cursor
            // already includes the old off-by-one correction when applicable.
            ensure!(
                migration.component_rotation_deg.is_finite(),
                "invalid component rotation"
            );
            let location = xml::child(feeder, "location").context("missing tray location")?;
            attributes.push((
                "component-rotation-in-tray",
                migration.component_rotation_deg.to_string(),
            ));
            if migration.legacy_order {
                attributes.push(("legacy-picking-in-progress", true.to_string()));
            }
            let legacy = feeder
                .attribute_node("tray-rotation")
                .context("missing legacy tray rotation")?;
            edits.push((legacy.range(), String::new()));
            edit_attributes(
                location,
                [("rotation", migration.tray_rotation_deg.to_string())],
                &mut edits,
            )?;
        }
    }
    edit_attributes(feeder, attributes, &mut edits)?;
    edits.sort_by_key(|(range, _)| range.start);
    let mut updated = source.to_owned();
    for (range, value) in edits.into_iter().rev() {
        updated.replace_range(range, &value);
    }
    Ok(updated)
}

fn edit_attributes(
    node: Element<'_, '_>,
    attributes: impl IntoIterator<Item = (&'static str, String)>,
    edits: &mut Vec<(Range<usize>, String)>,
) -> Result<()> {
    let mut new_attributes = String::new();
    for (name, value) in attributes {
        if let Some(attribute) = node.attribute_node(name) {
            edits.push((attribute.range_value(), value));
        } else {
            new_attributes.push_str(&format!(" {name}=\"{value}\""));
        }
    }
    if !new_attributes.is_empty() {
        let end = node
            .attributes()
            .next_back()
            .context("missing attributes in feeder element")?
            .range()
            .end;
        edits.push((end..end, new_attributes));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STANDARD: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceTrayFeeder" id="T" tray-count-x="3" tray-count-y="2" feed-count = '1'>
  <location units="Millimeters" x="30" y="35" z="-10" rotation="45"/>
  <offsets units="Millimeters" x="2" y="2"/>
</feeder>"#;
    const ROTATED: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceRotatedTrayFeeder" id="R" tray-count-cols="3" tray-count-rows="2" component-rotation-in-tray="45">
  <location units="Millimeters" x="30" y="35" z="-10" rotation="25"/>
  <offsets units="Millimeters" x="2" y="2"/>
</feeder>"#;

    const STRIP: &str = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" id="S" standard-eia-481="true" vision-enabled="false" max-feed-count="2" feed-count='0'>
  <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
  <reference-hole-location units="Millimeters" x="30" y="35" z="-10"/>
  <last-hole-location units="Millimeters" x="38.2" y="35" z="-10"/>
  <part-pitch units="Millimeters" value="2"/>
</feeder>"#;

    fn machine(feeders: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?>\n<!-- keep feed-count=\"17\" -->\n<openpnp-machine><machine><feeders>{feeders}</feeders></machine></openpnp-machine>\n"
        )
    }

    #[test]
    fn persists_standard_and_rotated_tray_pockets_preserving_other_xml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.xml");
        let source = machine(&format!("{STANDARD}\n{ROTATED}"));
        fs::write(&path, &source).unwrap();
        let mut trays = TrayCursors::load(&path).unwrap();
        trays.confirm_pick("T", 2).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            source.replace("feed-count = '1'", "feed-count = '2'")
        );
        trays.confirm_pick("R", 1).unwrap();
        let mut reopened = TrayCursors::load(&path).unwrap();
        reopened.confirm_pick("R", 2).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            source
                .replace("feed-count = '1'", "feed-count = '2'")
                .replace(
                    "component-rotation-in-tray=\"45\"",
                    "component-rotation-in-tray=\"45\" feed-count=\"2\""
                )
        );
    }

    #[test]
    fn standard_tray_persists_skip_next_and_disable_feed_options() {
        let skip = STANDARD.replace(
            "feed-count = '1'",
            r#"feed-count = '0' feed-options="SkipNext""#,
        );
        let updated = update_cursor(&machine(&skip), "T", 1, false).unwrap();
        let doc = Document::parse(&updated).unwrap();
        let feeder = doc
            .descendants()
            .find(|node| node.has_tag_name("feeder"))
            .unwrap();
        assert_eq!(feeder.attribute("feed-count"), Some("1"));
        assert_eq!(feeder.attribute("feed-options"), Some("Normal"));
        let next = update_cursor(&updated, "T", 2, false).unwrap();
        let doc = Document::parse(&next).unwrap();
        let feeder = doc
            .descendants()
            .find(|node| node.has_tag_name("feeder"))
            .unwrap();
        assert_eq!(feeder.attribute("feed-count"), Some("2"));

        let skip_later = STANDARD.replace(
            "feed-count = '1'",
            r#"feed-count = '1' feed-options="SkipNext""#,
        );
        let held = update_cursor(&machine(&skip_later), "T", 1, false).unwrap();
        let doc = Document::parse(&held).unwrap();
        let feeder = doc
            .descendants()
            .find(|node| node.has_tag_name("feeder"))
            .unwrap();
        assert_eq!(feeder.attribute("feed-count"), Some("1"));
        assert_eq!(feeder.attribute("feed-options"), Some("Normal"));

        let disable = STANDARD.replace(
            "feed-count = '1'",
            r#"feed-count = '1' feed-options="Disable""#,
        );
        let held = update_cursor(&machine(&disable), "T", 1, false).unwrap();
        let doc = Document::parse(&held).unwrap();
        let feeder = doc
            .descendants()
            .find(|node| node.has_tag_name("feeder"))
            .unwrap();
        assert_eq!(feeder.attribute("feed-count"), Some("1"));
        assert_eq!(feeder.attribute("feed-options"), Some("Disable"));
        assert!(update_cursor(&held, "T", 2, false).is_err());
    }

    #[test]
    fn migrates_a_legacy_rotated_tray_without_reapplying_its_cursor_correction() {
        for (saved, first, legacy_order) in [(0, 1, None), (1, 3, Some("true"))] {
            let feeder = ROTATED.replace(
                "component-rotation-in-tray=\"45\"",
                &format!("feed-count=\"{saved}\" tray-rotation=\"10\""),
            );
            let source = machine(&feeder);
            let updated = update_cursor(&source, "R", first, false).unwrap();
            let doc = Document::parse(&updated).unwrap();
            let feeder = doc
                .descendants()
                .find(|node| node.has_tag_name("feeder"))
                .unwrap();
            assert_eq!(feeder.attribute("tray-rotation"), None);
            assert_eq!(feeder.attribute("component-rotation-in-tray"), Some("15"));
            assert_eq!(feeder.attribute("legacy-picking-in-progress"), legacy_order);
            assert_eq!(
                xml::location(feeder, "location").unwrap().rotation_deg,
                10.0
            );
            assert!(update_cursor(&updated, "R", first + 1, false).is_ok());
        }
    }

    #[test]
    fn static_strip_cursor_resumes_at_the_next_pocket_after_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.xml");
        let source = machine(STRIP);
        fs::write(&path, &source).unwrap();
        let pick = |xml: &str| {
            let doc = Document::parse(xml).unwrap();
            let node = doc
                .descendants()
                .find(|node| node.has_tag_name("feeder"))
                .unwrap();
            let strip = Feeder::parse(node, "S").unwrap();
            strip.feed(&mut strip.cursor()).unwrap().unwrap()
        };
        let first = pick(&source);
        assert_eq!(first.pocket, Some(1));
        assert_eq!(first.pick_pose.unwrap().rotation_deg, 180.0);
        TrayCursors::load(&path)
            .unwrap()
            .confirm_pick("S", 1)
            .unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert_eq!(saved, source.replace("feed-count='0'", "feed-count='1'"));
        let second = pick(&saved);
        assert_eq!(second.pocket, Some(2));
        let shift = second.pick_pose.unwrap().x_mm - first.pick_pose.unwrap().x_mm;
        assert!((shift - 2.05).abs() < 1e-8);
        let mut reopened = TrayCursors::load(&path).unwrap();
        reopened.confirm_pick("S", 2).unwrap();
        assert!(reopened.confirm_pick("S", 3).is_err());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            source.replace("feed-count='0'", "feed-count='2'")
        );
    }

    #[test]
    fn only_uses_configured_holes_for_an_explicitly_static_strip() {
        for vision in ["", "vision-enabled=\"true\""] {
            let source = machine(&STRIP.replace(r#"vision-enabled="false""#, vision));
            let error = update_cursor(&source, "S", 1, false).unwrap_err();
            assert!(format!("{error:#}").contains("requires camera alignment"));
        }
        let missing_reference_z = STRIP.replace(
            r#"<reference-hole-location units="Millimeters" x="30" y="35" z="-10"/>"#,
            r#"<reference-hole-location units="Millimeters" x="30" y="35"/>"#,
        );
        let error = update_cursor(&machine(&missing_reference_z), "S", 1, false).unwrap_err();
        assert!(format!("{error:#}").contains("requires saved reference hole X/Y/Z"));
    }

    #[test]
    fn only_observed_confirmation_persists_a_vision_strip_cursor() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("machine.xml");
        let source = machine(&STRIP.replace(r#"vision-enabled="false""#, ""));
        fs::write(&path, &source).unwrap();
        let mut cursors = TrayCursors::load(&path).unwrap();
        assert!(cursors.confirm_pick("S", 1).is_err());
        assert!(cursors.confirm_observed_pick("S", 2).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
        cursors.confirm_observed_pick("S", 1).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            source.replace("feed-count='0'", "feed-count='1'")
        );

        fs::write(&path, machine(STRIP)).unwrap();
        let mut cursors = TrayCursors::load(&path).unwrap();
        assert!(cursors.confirm_observed_pick("S", 1).is_err());
        cursors.confirm_pick("S", 1).unwrap();
    }

    #[test]
    fn refuses_out_of_order_picks_and_external_xml_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.xml");
        let source = machine(STANDARD);
        fs::write(&path, &source).unwrap();
        let mut trays = TrayCursors::load(&path).unwrap();
        assert!(trays.confirm_pick("T", 3).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
        let changed = source.replace("feed-count = '1'", "feed-count = '0'");
        fs::write(&path, &changed).unwrap();
        assert!(trays.confirm_pick("T", 2).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }
}
