/**
 * One game whose picture somebody chooses, as every PC that has it names it: Home and All games show copies on several
 * PCs as one card, and a choice holds for all of them.
 */
package com.limelight.console;

import android.content.Context;
import android.os.Bundle;

import com.limelight.grid.assets.ChosenPictures;
import com.limelight.nativeapi.ConsoleSnapshot;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;

import java.util.ArrayList;
import java.util.List;
import java.util.function.BiConsumer;
import java.util.function.Function;

public final class PictureChoice {
    private static final String TITLE = "title", HOSTS = "hosts", IDS = "ids", NAMES = "names", UUIDS = "uuids", STABLE = "stable";

    public final String title;
    /** What the PC says about the copy the card shows; null for a game of a classic list. */
    private ConsoleSnapshot.Source source;
    /** The PC and the app the card shows, first; then the other copies. */
    private final List<String> hosts = new ArrayList<>();
    private final List<NvApp> apps = new ArrayList<>();

    /** The game as one PC's own list has it. */
    public PictureChoice(String hostUuid, NvApp app) {
        title = app.getAppName();
        add(hostUuid, app);
    }

    private PictureChoice(String title) {
        this.title = title;
    }

    /** The game {@code source} and its {@code copies} on other PCs, the same source among them or not. */
    static PictureChoice of(String title, String hostUuid, int appId, ConsoleSnapshot.Source source, List<ConsoleSnapshot.Source> copies) {
        PictureChoice choice = new PictureChoice(title);
        choice.source = source;
        choice.add(hostUuid, CoverLoaders.appOf(title, appId, source));
        for (ConsoleSnapshot.Source copy : copies) {
            if (copy.appId == 0 || copy.hostUuid.equals(hostUuid) && copy.appId == appId) continue;
            choice.add(copy.hostUuid, CoverLoaders.appOf(copy.title, copy.appId, copy));
        }
        return choice;
    }

    private void add(String hostUuid, NvApp app) {
        hosts.add(hostUuid);
        apps.add(app);
    }

    /** The PC whose copy the card shows. */
    String hostUuid() {
        return hosts.get(0);
    }

    NvApp app() {
        return apps.get(0);
    }

    ConsoleSnapshot.Source source() {
        return source;
    }

    /** The app as it looks without a choice: with the PC's cover, or the one looked up. */
    NvApp automaticApp() {
        NvApp app = app(), automatic = new NvApp(app.getAppName(), app.getAppId(), app.isHdrSupported());
        automatic.setAppUuid(app.getAppUuid());
        automatic.setStableId(app.getStableId());
        automatic.setGameId(app.getGameId());
        automatic.setStoreEntry(app.getStoreSource(), app.getStoreId());
        automatic.setArtVersion(app.getArtVersion());
        automatic.setAutomaticPicture();
        return automatic;
    }

    /** Goes through the game's copies on the PCs this device still knows. */
    void eachOn(Function<String, ComputerDetails> hostOf, BiConsumer<ComputerDetails, NvApp> copy) {
        for (int i = 0; i < apps.size(); i++) {
            ComputerDetails host = hostOf.apply(hosts.get(i));
            if (host != null) copy.accept(host, apps.get(i));
        }
    }

    /** What the card shows now, by key. */
    String artKey(Context context) {
        return ChosenPictures.artKey(context, hostUuid(), app());
    }

    /** Shows {@code picture}, an image file's bytes, from now on, or Nightjar's own tile for null. Off the main thread. */
    boolean show(Context context, byte[] picture) {
        boolean kept = true;
        for (int i = 0; i < apps.size(); i++) kept &= ChosenPictures.choose(context, hosts.get(i), apps.get(i), picture);
        return kept;
    }

    /** Leaves the picture to the PC and the lookup again. Off the main thread. */
    boolean automatic(Context context) {
        boolean kept = true;
        for (int i = 0; i < apps.size(); i++) kept &= ChosenPictures.automatic(context, hosts.get(i), apps.get(i));
        return kept;
    }

    /** What finds the game again after Android made the screen anew while a picture was picked. */
    Bundle save() {
        int count = apps.size();
        int[] ids = new int[count];
        String[] names = new String[count], uuids = new String[count], stable = new String[count];
        for (int i = 0; i < count; i++) {
            NvApp app = apps.get(i);
            ids[i] = app.getAppId();
            names[i] = app.getAppName();
            uuids[i] = app.getAppUuid();
            stable[i] = app.getStableId();
        }
        Bundle saved = new Bundle();
        saved.putString(TITLE, title);
        saved.putStringArrayList(HOSTS, new ArrayList<>(hosts));
        saved.putIntArray(IDS, ids);
        saved.putStringArray(NAMES, names);
        saved.putStringArray(UUIDS, uuids);
        saved.putStringArray(STABLE, stable);
        return saved;
    }

    static PictureChoice restore(Bundle saved) {
        List<String> hosts = saved == null ? null : saved.getStringArrayList(HOSTS);
        if (hosts == null || hosts.isEmpty()) return null;
        int[] ids = saved.getIntArray(IDS);
        String[] names = saved.getStringArray(NAMES), uuids = saved.getStringArray(UUIDS), stable = saved.getStringArray(STABLE);
        PictureChoice choice = new PictureChoice(saved.getString(TITLE));
        for (int i = 0; i < hosts.size(); i++) {
            NvApp app = new NvApp(names[i], ids[i], false);
            app.setAppUuid(uuids[i]);
            app.setStableId(stable[i]);
            choice.add(hosts.get(i), app);
        }
        return choice;
    }
}
