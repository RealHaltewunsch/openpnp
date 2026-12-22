package org.openpnp.spi.base;

import java.util.LinkedList;

import javax.swing.Icon;
import javax.swing.SwingUtilities;

import org.openpnp.ConfigurationListener;
import org.openpnp.Translations;
import org.openpnp.gui.FeedersPanel;
import org.openpnp.gui.MainFrame;
import org.openpnp.gui.support.Icons;
import org.openpnp.gui.support.PropertySheetWizardAdapter;
import org.openpnp.model.AbstractModelObject;
import org.openpnp.model.Configuration;
import org.openpnp.model.LengthUnit;
import org.openpnp.model.Location;
import org.openpnp.model.Part;
import org.openpnp.spi.Feeder;
import org.openpnp.spi.Nozzle;
import org.pmw.tinylog.Logger;
import org.simpleframework.xml.Attribute;
import org.simpleframework.xml.Element;

public abstract class AbstractFeeder extends AbstractModelObject implements Feeder {
    /**
     * History:
     *
     * Note: Can't actually use the @Version annotation because of a bug in SimpleXML. See
     * http://sourceforge.net/p/simple/mailman/message/27887562/
     *
     * 1.0: Initial revision.
     * 1.1: Migrate retryCount to feedRetryCount and zero out pickRetryCount for initial release
     *      of feature.
     */
    @Attribute(required=false)
    private double version = 1.0;

    @Attribute
    protected String id;

    @Attribute(required = false)
    protected String name;

    @Attribute
    protected boolean enabled;

    @Attribute
    protected String partId;

    /**
     * Note: This is feedRetryCount in reality. It was left as retryCount for backwards
     * compatibility when pickRetryCount was added.
     *
     * TODO Migration has been added and this can be removed after 2021-12-29.
     */
    @Attribute(required=false)
    protected Integer retryCount = 3;

    @Attribute(required=false)
    protected int feedRetryCount = 3;

    @Attribute(required = false)
    protected int pickRetryCount = 3;

    protected Part part;

    @Element
    protected Location location = new Location(LengthUnit.Millimeters);

    @Attribute(required=false)
    protected FeedOptions feedOptions = FeedOptions.Normal;

    /**
     * Additional feed options which enable feeder implement skipping physical movement.
     * The implementation is on feeder itself as even movement is disabled then still
     * a vision may be requested
     */
    public enum FeedOptions {
        Normal("Normal feed"),
        SkipNext("Skip next feed"),
        Disable("Disable feed");

        private String name;

        FeedOptions(String name) {
            this.name = name;
        }

        public String toString() {
            return name;
        }
    }

    public AbstractFeeder() {
        this.id = Configuration.createId("FDR");
        this.name = getClass().getSimpleName();
        Configuration.get().addListener(new ConfigurationListener.Adapter() {
            @Override
            public void configurationLoaded(Configuration configuration) throws Exception {
                part = configuration.getPart(partId);

                if (version == 1.0) {
                    feedRetryCount = retryCount;
                    retryCount = null;
                    pickRetryCount = 0;
                    version = 1.1;
                }
            }
        });
    }

    @Override
    public String getId() {
        return id;
    }

    @Override
    public boolean isEnabled() {
        return enabled;
    }

    @Override
    public void setEnabled(boolean enabled) {
        Object oldValue = this.enabled;
        this.enabled = enabled;
        firePropertyChange("enabled", oldValue, enabled);
        if(enabled) {
            // enabling a feeder clears all faults
            jobFaults = null;
        }
        updateView();
    }

    public Location getLocation() {
        return location;
    }

    public void setLocation(Location location) {
        Object oldValue = this.location;
        this.location = location;
        firePropertyChange("location", oldValue, location);
    }

    /**
     * @return True if feeder supports FeedOptions
     */
    public boolean supportsFeedOptions() {
        return false;
    }

    @Override
    public Location getJobPreparationLocation()  {
        // the default feeder has no prep. location
        return null;
    }

    @Override
    public void prepareForJob(boolean visit) throws Exception {
        // the default feeder needs no prep.
    }

    public FeedOptions getFeedOptions() {
        return feedOptions;
    }

    public void setFeedOptions(FeedOptions feedOptions) {
        Object oldValue = this.feedOptions;
        this.feedOptions = feedOptions;
        firePropertyChange("feedOptions", oldValue, feedOptions);
    }

    @Override
    public void setPart(Part part) {
        Part oldValue = this.part;
        this.part = part;
        firePropertyChange("part", oldValue, part);
        if (part != null) {
            this.partId = part.getId();
        }
        else {
            this.partId = "";
        }
        // Also notify the old/new part that the feeder count has changed.
        if (oldValue != null) {
            oldValue.setAssignedFeeders(-1);
        }
        if (part != null) {
            part.setAssignedFeeders(+1);
        }
    }

    @Override
    public Part getPart() {
        return part;
    }

    @Override
    public String getName() {
        return name;
    }

    @Override
    public void setName(String name) {
        this.name = name;
        firePropertyChange("name", null, name);
    }

    @Override
    public Icon getPropertySheetHolderIcon() {
        return Icons.feeder;
    }

    public int getFeedRetryCount() {
        return feedRetryCount;
    }

    public void setFeedRetryCount(int feedRetryCount) {
        this.feedRetryCount = feedRetryCount;
        firePropertyChange("feedRetryCount", null, feedRetryCount);
    }

    public int getPickRetryCount() {
        return pickRetryCount;
    }

    public void setPickRetryCount(int pickRetryCount) {
        this.pickRetryCount = pickRetryCount;
        firePropertyChange("pickRetryCount", null, pickRetryCount);
    }

    @Override
    public PropertySheet[] getPropertySheets() {
        return new PropertySheet[] {new PropertySheetWizardAdapter(getConfigurationWizard(),
                Translations.getString("AbstractFeeder.ConfigurationWizard.title"))}; //$NON-NLS-1$
    }

    public void postPick(Nozzle nozzle) throws Exception { }

    @Override
    public boolean canTakeBackPart() {
        return false;   // default feeder does not take back parts
    }

    /**
     * Do general sanity for takeBackPart(). Intended to call from feeder implementation.
     */
    @Override
    public void takeBackPart(Nozzle nozzle) throws Exception {
        // first check if we can and want to take back this part (should be always be checked before calling, but to be sure)
        if (nozzle.getPart() == null) {
            throw new UnsupportedOperationException(
                String.format(Translations.getString("ReferenceFeeder.TakePartBack.NoPart.Exception.Message"),   //$NON-NLS-1$
                nozzle.getName())
            );
        }
        if (!nozzle.getPart().equals(getPart())) {
            throw new UnsupportedOperationException(
                String.format(Translations.getString("ReferenceFeeder.TakePartBack.PartMismatch.Exception.Message"),    //$NON-NLS-1$
                getName(), nozzle.getPart().getId(), getPart().getId())
            );
        }
        if (!canTakeBackPart()) {
            throw new UnsupportedOperationException(
                String.format(Translations.getString("ReferenceFeeder.TakePartBack.NoFreeSlot.Exception.Message"),    //$NON-NLS-1$
                getName())
            );
        }
    }

    /**
     * Put part back to pick location and check if part off. Intended to to call from particular takeBackPart() implementation
     * @param nozzle
     * @throws Exception
     */
    protected void putPartBack(Nozzle nozzle) throws Exception {

        // ok, now put the part back on the location of the last pick
        nozzle.moveToPickLocation(this);
        nozzle.place();
        nozzle.moveToSafeZ();
        if (nozzle.isPartOffEnabled(Nozzle.PartOffStep.AfterPlace) && !nozzle.isPartOff()) {
            throw new Exception(
                String.format(Translations.getString("ReferenceFeeder.TakePartBack.Failed.Exception.Message"),    //$NON-NLS-1$
                getName())
            );
        }
    }

    // This vector of bits is a record of whether the outcome of the job processor using this feeder
    // was success or failure.
    private LinkedList<Boolean> jobFaults;

    public void recordJobSuccess(int windowSize) {
        addJobFault(false,windowSize);
        updateView();
    }

    public void recordJobFault(int faultLimit,int windowSize,Exception e) {
        addJobFault(true,windowSize);
        //
        long faultCount = jobFaults.stream().filter(f->f).count();
        if(faultCount>0) {
            Logger.info("{} faults {} {}",this,summariseJobFaults(),e);
        }
        if(isEnabled() && faultCount>=faultLimit && faultLimit>0) {
            Logger.info("{} disabled due to fault limit",this);
            setEnabled(false);
        }
        updateView();
    }

    private void addJobFault(boolean fault,int windowSize) {
        if (jobFaults == null) {
            jobFaults = new LinkedList<Boolean>();
        }
        jobFaults.addFirst(fault);
        if (windowSize<1) {
            windowSize = 1;
        }
        while(jobFaults.size()>windowSize) {
            jobFaults.removeLast();
        }
    }

    public String summariseJobFaults() {
        String r = "";
        boolean anyFaultsFound = false;
        if (jobFaults != null) {
            for (boolean f : jobFaults) {
                if (f) {
                    anyFaultsFound = true;
                    r += "X";
                } else {
                    r += "-";
                }
            }
        }
        if (anyFaultsFound) {
            return r;
        } else {
            return "";
        }
    }

    private void updateView() {
        SwingUtilities.invokeLater(() -> {
            MainFrame mainFrame = MainFrame.get();
            if (mainFrame!=null) {
                FeedersPanel panel = mainFrame.getFeedersTab();
                if (panel!=null) {
                    panel.refresh(this);
                }
            }
        });
    }

    public Priority getPriority() {
        return priority;
    }

    public void setPriority(Priority priority) {
        Object oldValue = this.priority;
        this.priority = priority;
        firePropertyChange("priority", oldValue, priority);
    }

    @Attribute(required=false)
    protected Priority priority = Priority.Normal;

}
