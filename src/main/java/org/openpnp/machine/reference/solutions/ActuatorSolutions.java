/*
 * Copyright (C) 2022 <mark@makr.zone>
 * inspired and based on work
 * Copyright (C) 2011 Jason von Nieda <jason@vonnieda.org>
 * 
 * This file is part of OpenPnP.
 * 
 * OpenPnP is free software: you can redistribute it and/or modify it under the terms of the GNU
 * General Public License as published by the Free Software Foundation, either version 3 of the License,
 * or (at your option) any later version.
 * 
 * OpenPnP is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even
 * the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General
 * Public License for more details.
 * 
 * You should have received a copy of the GNU General Public License along with OpenPnP. If not, see
 * <http://www.gnu.org/licenses/>.
 * 
 * For more information about OpenPnP visit http://openpnp.org
 */

package org.openpnp.machine.reference.solutions;

import org.openpnp.model.Configuration;
import org.openpnp.model.Solutions;
import org.openpnp.model.Solutions.Milestone;
import org.openpnp.model.Solutions.Severity;
import org.openpnp.spi.Actuator;
import org.openpnp.spi.Machine;

/**
 * Issues & Solutions helper for actuators.
 *
 * After the motion-control cutover the G-code specific command suggestions live in the Rust
 * controller configuration. The remaining Java helper keeps generic actuator presence and driver
 * assignment checks so callers in the Java panels and solutions can stay unchanged.
 */
public class ActuatorSolutions implements Solutions.Subject {
    private final Actuator actuator;
    private Machine machine;

    public ActuatorSolutions(Actuator actuator) {
        this.actuator = actuator;
        this.machine = Configuration.get().getMachine();
    }

    @Override
    public void findIssues(Solutions solutions) {
        if (solutions.isTargeting(Milestone.Basics)) {
            // No global issues so far (they are triggered from where the actuator is assigned).
        }
    }

    public static void findActuateIssues(Solutions solutions, Solutions.Subject holder, Actuator actuator,
            String qualifier, String uri) {
        if (actuator == null) {
            solutions.add(new Solutions.PlainIssue(
                    holder,
                    holder.getSubjectText() + " is missing a " + qualifier + " actuator.",
                    "Create and assign a " + qualifier + " actuator as described in the Wiki.",
                    Severity.Warning,
                    uri));
        }
        else if (actuator.getDriver() == null && !actuator.isDriverless()) {
            solutions.add(new Solutions.PlainIssue(
                    actuator,
                    "The " + qualifier + " actuator " + actuator.getName() + " has no driver assigned.",
                    "Assign a driver as described in the Wiki.",
                    Severity.Warning,
                    "https://github.com/openpnp/openpnp/wiki/Setup-and-Calibration%3A-Actuators#driver-assignment"));
        }
    }

    public static void findActuatorReadIssues(Solutions solutions, Solutions.Subject holder, Actuator actuator,
            String qualifier, String uri) {
        if (actuator == null) {
            solutions.add(new Solutions.PlainIssue(
                    holder,
                    holder.getSubjectText() + " is missing a " + qualifier + " actuator.",
                    "Create and assign a " + qualifier + " actuator as described in the Wiki.",
                    Severity.Warning,
                    uri));
        }
    }
}
