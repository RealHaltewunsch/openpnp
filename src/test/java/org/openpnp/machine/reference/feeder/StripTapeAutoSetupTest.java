package org.openpnp.machine.reference.feeder;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

import java.util.ArrayList;
import java.util.List;

import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.openpnp.machine.reference.ReferenceMachine;
import org.openpnp.model.Configuration;
import org.openpnp.model.Length;
import org.openpnp.model.LengthUnit;
import org.openpnp.model.Location;

class StripTapeAutoSetupTest {
    private static final LengthUnit MM = LengthUnit.Millimeters;

    @BeforeEach
    void configureMachine() {
        Configuration.initialize();
        Configuration.get().setMachine(new ReferenceMachine());
    }

    @Test
    void skipsWrongPhaseAndEmptyPocketsThenFeedsAtEightMillimeters() throws Exception {
        ReferenceStripFeeder feeder = new ReferenceStripFeeder();
        List<Location> holes = List.of(holeAt(0), holeAt(4), holeAt(8), holeAt(12), holeAt(16), holeAt(20));
        List<Double> tried = new ArrayList<>();
        ReferenceStripFeeder.AutoSetupResult result = feeder.findOccupiedPocket(holes, new Length(5.5, MM),
                8, 0, pick -> {
                    tried.add(pick.getX());
                    assertEquals(5.5, pick.getY(), 0.0001);
                    assertEquals(5.1, pick.getZ(), 0.0001);
                    return pick.getX() > 13;
                });

        assertArrayEquals(new double[] {2, 6, 10, 14}, tried.stream().mapToDouble(Double::doubleValue).toArray(), 0.0001);
        feeder.setReferenceHoleLocation(result.reference);
        feeder.setLastHoleLocation(result.last);
        feeder.setReferenceHoleToPartLinear(result.linearOffset);
        feeder.setTapeWidth(new Length(12, MM));
        feeder.setPartPitch(new Length(8, MM));
        assertEquals(14, feeder.getPickLocation().getX(), 0.0001);
        feeder.setFeedCount(2);
        assertEquals(22, feeder.getPickLocation().getX(), 0.0001);
    }

    @Test
    void detectsPocketAlongsideHoleForTwoMillimeterTape() throws Exception {
        ReferenceStripFeeder feeder = new ReferenceStripFeeder();
        List<Location> holes = List.of(holeAt(12), holeAt(8), holeAt(4), holeAt(0));
        ReferenceStripFeeder.AutoSetupResult result = feeder.findOccupiedPocket(holes, new Length(3.5, MM),
                2, 0, pick -> pick.getX() == 8);
        assertEquals(8, result.reference.getX());
        assertEquals(0, result.linearOffset.getValue());
    }

    @Test
    void rejectsTapeWhenNoPocketIsConfirmed() {
        ReferenceStripFeeder feeder = new ReferenceStripFeeder();
        List<Location> holes = List.of(holeAt(0), holeAt(4), holeAt(8));
        assertThrows(Exception.class, () -> feeder.findOccupiedPocket(holes, new Length(5.5, MM), 8, 0,
                pick -> false));
    }

    @Test
    void aimingAtHolesUsesSavedDirectionOnlyForTheSameStrip() throws Exception {
        List<Location> holes = new ArrayList<>(List.of(holeAt(0), holeAt(4), holeAt(8)));
        Location otherStrip = new Location(MM, 8, 5.5, 5.1, 0);
        assertThrows(Exception.class, () -> ReferenceStripFeeder.orientSetupHoles(
                holes, holeAt(0), otherStrip, holeAt(4), 5.5));
        ReferenceStripFeeder.orientSetupHoles(holes, holeAt(0), holeAt(8), holeAt(4), 5.5);
        assertEquals(8, holes.get(0).getX());
    }

    @Test
    void fourSprocketIntervalsRefineEightMillimeterPartPitch() throws Exception {
        ReferenceStripFeeder feeder = new ReferenceStripFeeder();
        feeder.setPartPitch(new Length(8, MM));
        feeder.setReferenceHoleLocation(new Location(MM, 57.765, 152.757, 5.1, 0));
        feeder.setLastHoleLocation(new Location(MM, 57.969, 136.700, 5.1, 0));
        Location firstPick = feeder.getPickLocation();
        feeder.setFeedCount(2);
        assertEquals(8.029148, firstPick.getLinearDistanceTo(feeder.getPickLocation()), 0.000001);
        assertEquals(8, feeder.getPartPitch().getValue());
    }

    private static Location holeAt(double x) {
        return new Location(MM, x, 0, 5.1, 0);
    }
}
