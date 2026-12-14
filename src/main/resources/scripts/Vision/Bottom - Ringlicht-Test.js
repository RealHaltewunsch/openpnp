// Use the shared Datum pick and Bottom focus workflow in ring-light mode.
(function () {
    'use strict';
    var File = Java.type('java.io.File');
    var HashMap = Java.type('java.util.HashMap');
    var source = new File(scripting.getScriptsDirectory(), 'Vision/Bauteile - N1 und N2 Bildserie.js');
    var options = new HashMap();
    options.put('bottomRingSweep', true);
    scripting.execute(source, options);
}());
