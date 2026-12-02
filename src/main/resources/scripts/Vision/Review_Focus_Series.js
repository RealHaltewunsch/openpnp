// Offline review of an existing capture folder. Does not access the machine or the autofocus score.
(function () {
    'use strict';
    var File = Java.type('java.io.File');
    var Files = Java.type('java.nio.file.Files');
    var UTF8 = Java.type('java.nio.charset.StandardCharsets').UTF_8;
    var ImageIO = Java.type('javax.imageio.ImageIO');
    var Swing = Java.type('javax.swing.SwingUtilities');
    var Dialog = Java.type('javax.swing.JOptionPane');
    var title = 'Fokusreferenz bewerten';
    var root = new File(config.getConfigurationDirectory(), 'vision-data');

    function review() {
        var chooser = new javax.swing.JFileChooser(root);
        chooser.setFileSelectionMode(javax.swing.JFileChooser.DIRECTORIES_ONLY);
        chooser.setDialogTitle('Aufnahmeordner focus-… auswaehlen');
        if (chooser.showOpenDialog(gui) !== javax.swing.JFileChooser.APPROVE_OPTION) return;
        var folder = chooser.getSelectedFile();
        var session = JSON.parse(String(Files.readString(new File(folder, 'session.json').toPath(), UTF8)));
        if (session.status !== 'completed' || session.script !== 'Collect_Focus_Series.js') {
            throw new Error('Waehle einen abgeschlossenen Ordner von Collect_Focus_Series.');
        }
        var frames = String(Files.readString(new File(folder, 'frames.jsonl').toPath(), UTF8))
            .trim().split(/\r?\n/).map(function (line) { return JSON.parse(line); });
        var results = [];
        for (var i = 0; i < session.nozzles.length; i++) {
            var nozzle = session.nozzles[i];
            var images = frames.filter(function (frame) { return frame.nozzle_name === nozzle; });
            var choices = ['Unsicher'].concat(images.map(function (frame) {
                return 'Z ' + frame.requested_z_mm + ' mm · Bild ' + frame.focus_repeat;
            }));
            var combo = new javax.swing.JComboBox(Java.to(choices, 'java.lang.String[]'));
            var preview = new javax.swing.JLabel('Ebene und Wiederholung zum Vergleichen auswaehlen.',
                javax.swing.SwingConstants.CENTER);
            preview.setPreferredSize(new java.awt.Dimension(448, 448));
            combo.addActionListener(function () {
                var choice = combo.getSelectedIndex();
                preview.setIcon(null);
                if (choice === 0) {
                    preview.setText('Keine sichere Ebene ausgewählt.');
                    return;
                }
                try {
                    var name = images[choice - 1].image;
                    if (!/^\d+\.png$/.test(name)) throw new Error('Ungueltiger Bildname.');
                    var image = ImageIO.read(new File(folder, name));
                    if (image === null) throw new Error('Bild konnte nicht gelesen werden: ' + name);
                    var size = Math.min(224, image.getWidth(), image.getHeight());
                    var crop = image.getSubimage(Math.floor((image.getWidth() - size) / 2),
                        Math.floor((image.getHeight() - size) / 2), size, size);
                    preview.setIcon(new javax.swing.ImageIcon(crop.getScaledInstance(448, 448, java.awt.Image.SCALE_REPLICATE)));
                }
                catch (error) {
                    preview.setText(String(error));
                    return;
                }
                preview.setText('');
            });
            var panel = new javax.swing.JPanel(new java.awt.BorderLayout(0, 8));
            panel.add(new javax.swing.JLabel(nozzle + ' · ' + session.tip_label
                + ' · schärfste Kante an der Saugbohrung wählen'), java.awt.BorderLayout.NORTH);
            panel.add(preview, java.awt.BorderLayout.CENTER);
            panel.add(combo, java.awt.BorderLayout.SOUTH);
            if (Dialog.showConfirmDialog(gui, panel, title, Dialog.OK_CANCEL_OPTION) !== Dialog.OK_OPTION) return;
            var selected = combo.getSelectedIndex();
            var frame = selected > 0 && preview.getIcon() !== null ? images[selected - 1] : null;
            results.push({ nozzle_name: nozzle, status: frame === null ? 'uncertain' : 'selected',
                requested_z_mm: frame === null ? null : frame.requested_z_mm,
                z_mm: frame === null ? null : frame.z_mm, image: frame === null ? null : frame.image });
        }
        var output = new File(folder, 'focus-reference.json');
        if (output.exists() && Dialog.showConfirmDialog(gui, 'Vorhandene Bewertung ersetzen?', title,
                Dialog.YES_NO_OPTION) !== Dialog.YES_OPTION) return;
        Files.writeString(output.toPath(), JSON.stringify({ schema: 1, source: 'operator_visual',
            tip_label: session.tip_label, reviewed_at_utc: String(java.time.Instant.now()), nozzles: results }, null, 2), UTF8);
        Dialog.showMessageDialog(gui, 'Bewertung gespeichert in\n' + output);
    }

    var action = function () {
        try { review(); }
        catch (error) { Dialog.showMessageDialog(gui, String(error), title, Dialog.ERROR_MESSAGE); }
    };
    if (Swing.isEventDispatchThread()) action(); else Swing.invokeAndWait(action);
}());
