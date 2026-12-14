// Repeat the SOIC-8 capture under the currently configured Bottom illumination.
(function () {
    'use strict';
    var File = Java.type('java.io.File');
    var HashMap = Java.type('java.util.HashMap');
    var source = new File(scripting.getScriptsDirectory(), 'Vision/Bauteile - N1 und N2 Bildserie.js');
    var options = new HashMap();
    options.put('bottomRotationSeries', true);
    scripting.execute(source, options);
}());
