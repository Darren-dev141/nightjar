package com.limelight;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Point;
import android.os.Handler;
import android.os.Looper;
import android.view.Display;
import android.view.View;
import android.widget.LinearLayout;
import android.widget.Toast;

import com.limelight.binding.input.ControllerHandler;
import com.limelight.computers.RelaySender;
import com.limelight.console.HomeWake;
import com.limelight.console.HostWaker;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.http.NvHTTP;
import com.limelight.nvstream.http.PairingManager;
import com.limelight.nvstream.jni.NightjarPolicyJni;
import com.limelight.nvstream.wol.WakeOnLanSender;
import com.limelight.preferences.StreamProfiles;
import com.limelight.ui.ActionSheet;
import com.limelight.ui.BitrateSlider;
import com.limelight.ui.MenuRow;
import com.limelight.ui.StepSlider;
import com.limelight.utils.CacheHelper;
import com.limelight.utils.ServerHelper;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Function;

/**
 * Split screen's setup (see {@link SplitScreen}): the layout, the whole screen's resolution and bitrate and
 * the share each side gets, then for each side its PC, game, profile, sound output and microphone. Home's
 * list of PCs opens it; a stream opens it to add a second PC beside itself, its own side then fixed.
 */
public final class SplitScreenSetup {
    /** The resolutions offered besides the screen's own, as {width, height}. */
    static final int[][] RESOLUTIONS = {{3840, 2160}, {2560, 1440}, {1920, 1080}, {1280, 720}};
    /** One side as the sheet sets it up. */
    static final class Side {
        ComputerDetails pc;
        NvApp app;
        String profile;
        String audioOutput = "auto";
        String microphone = "auto";
    }

    private final Activity activity;
    /** The setup's own copies: what a PC answers while the setup is open is written into them. */
    private final List<ComputerDetails> pcs = new ArrayList<>();
    private final String uniqueId;
    /** Asks a PC once, now, and gives what is known of it then; it waits for the network. */
    private final Function<String, ComputerDetails> ask;
    /** The PCs being asked. */
    private final Set<String> asking = new HashSet<>();
    private final HomeWake wake;
    /** Set when a stream adds a second PC: its side is fixed, and it ends before split screen starts. */
    private final Runnable beforeStart;
    private final ActionSheet sheet;
    private SplitScreen.Layout layout = SplitScreen.Layout.SIDE_BY_SIDE;
    /** Null: the screen's own. */
    private int[] resolution;
    private int bitrateKbps;
    /** Shows the bitrate again after what it depends on (Automatic, a side's codec, the resolution) changed. */
    private Runnable showBitrate = () -> {};
    private int share = 50;
    private final Side[] sides = {new Side(), new Side()};
    /** Each side's rows, written again after a pick that changed both. */
    private final List<Runnable> showSides = new ArrayList<>();
    /** Writes the open list of PCs again. */
    private Runnable showPcs = () -> {};

    private SplitScreenSetup(Activity activity, List<ComputerDetails> paired, String uniqueId,
                             Function<String, ComputerDetails> ask, HostWaker.Sender packets, Runnable beforeStart,
                             Runnable closed) {
        this.activity = activity;
        for (ComputerDetails pc : paired) pcs.add(new ComputerDetails(pc));
        this.uniqueId = uniqueId;
        this.ask = ask;
        this.beforeStart = beforeStart;
        // The wait looks at the PC once a second: each look asks it again.
        wake = new HomeWake(activity, new Handler(Looper.getMainLooper()), uuid -> {
            ComputerDetails pc = known(uuid);
            if (pc != null) ask(pc);
            return pc;
        }, new RelaySender(activity, packets), this::showAnswers);
        sheet = new ActionSheet(activity, activity.getString(R.string.split_screen));
        sheet.subtitle().setSingleLine(false);
        sheet.setOnDismissListener(d -> {
            wake.cancel();
            closed.run();
        });
    }

    /**
     * The paired PCs among {@code all}: the ones split screen can stream from. A PC that has not answered yet, or not
     * the last time it was asked, has no pair state; the certificate saved with it says then that it is paired.
     */
    public static List<ComputerDetails> paired(List<ComputerDetails> all) {
        List<ComputerDetails> paired = new ArrayList<>();
        for (ComputerDetails pc : all) {
            if (pc != null && (pc.pairState == PairingManager.PairState.PAIRED
                    || pc.pairState == null && pc.serverCert != null)) paired.add(pc);
        }
        return paired;
    }

    /** The PC being streamed from, as the stream reaches it: it plays, whatever the last check of the saved PCs said. */
    static ComputerDetails streaming(ComputerDetails saved, String host, int port, int httpsPort) {
        ComputerDetails pc = new ComputerDetails(saved);
        pc.state = ComputerDetails.State.ONLINE;
        if (pc.activeAddress == null && host != null) pc.activeAddress = new ComputerDetails.AddressTuple(host, port);
        if (pc.httpsPort == 0) pc.httpsPort = httpsPort;
        return pc;
    }

    private ComputerDetails known(String uuid) {
        for (ComputerDetails pc : pcs) if (pc.uuid.equals(uuid)) return pc;
        return null;
    }

    /** Asks a PC beside the UI; its answer is shown wherever the PC is named. */
    private void ask(ComputerDetails pc) {
        if (!asking.add(pc.uuid)) return;
        new Thread(() -> {
            ComputerDetails read = null;
            try {
                read = ask.apply(pc.uuid);
            } catch (RuntimeException e) {
                com.limelight.LimeLog.warning("Split screen: a PC could not be asked: " + e);
            }
            ComputerDetails answer = read;
            activity.runOnUiThread(() -> {
                asking.remove(pc.uuid);
                if (answer != null) pc.update(answer);
                showAnswers();
            });
        }, "Split screen PC").start();
    }

    private void showAnswers() {
        showSides.forEach(Runnable::run);
        showPcs.run();
    }

    /** What stands beside a PC in the list: nothing, or that it is offline and that picking it wakes it. */
    private String offline(ComputerDetails pc) {
        if (pc.state != ComputerDetails.State.OFFLINE) return null;
        String offline = activity.getString(R.string.pc_offline);
        return !HostWaker.canWake(activity, pc) ? offline
                : activity.getString(R.string.settings_joined, offline, activity.getString(R.string.pc_action_wake));
    }

    private String pcText(Side side) {
        if (side.pc == null) return activity.getString(R.string.split_screen_pick_pc);
        return side.pc.state != ComputerDetails.State.OFFLINE ? side.pc.displayName()
                : activity.getString(R.string.settings_joined, side.pc.displayName(), activity.getString(R.string.pc_offline));
    }

    /** Whether Home offers split screen: two paired PCs, on a device that can show two streams side by side. */
    public static boolean offered(Activity activity, List<ComputerDetails> all) {
        return paired(all).size() >= 2 && GameSplitSide.available(activity);
    }

    /** Opens the setup from Home, for any two of the paired PCs in {@code all}. */
    public static void show(Activity activity, List<ComputerDetails> all, String uniqueId, Function<String, ComputerDetails> ask) {
        List<ComputerDetails> pcs = paired(all);
        if (!usable(activity, pcs.size(), R.string.split_screen_needs_two)) return;
        new SplitScreenSetup(activity, pcs, uniqueId, ask, pc -> WakeOnLanSender.sendWolPacket(activity, pc), null, () -> {}).open();
    }

    /**
     * Opens it from a stream of {@code app} on {@code pc}, which keeps the first side; {@code beforeStart}
     * ends that stream, leaving its game running, just before split screen starts. {@code ask} is used until
     * {@code closed} has run, at once where the setup does not open.
     */
    public static void showBeside(Activity activity, List<ComputerDetails> all, String uniqueId, Function<String, ComputerDetails> ask,
                                  ComputerDetails pc, NvApp app, Runnable beforeStart, Runnable closed) {
        List<ComputerDetails> pcs = paired(all);
        if (!usable(activity, pcs.size(), R.string.split_screen_needs_another)) {
            closed.run();
            return;
        }
        beside(activity, pcs, uniqueId, ask, asleep -> WakeOnLanSender.sendWolPacket(activity, asleep), pc, app, beforeStart, closed);
    }

    static void beside(Activity activity, List<ComputerDetails> pcs, String uniqueId, Function<String, ComputerDetails> ask,
                       HostWaker.Sender packets, ComputerDetails pc, NvApp app, Runnable beforeStart, Runnable closed) {
        SplitScreenSetup setup = new SplitScreenSetup(activity, pcs, uniqueId, ask, packets, beforeStart, closed);
        setup.pcs.replaceAll(one -> one.uuid.equals(pc.uuid) ? pc : one);
        setup.sides[0].pc = pc;
        setup.sides[0].app = app;
        setup.open();
    }

    /** Shows the setup and asks every PC that is not known to be there: it may have woken up since, or never been asked. */
    private void open() {
        fill();
        for (ComputerDetails pc : pcs) if (pc.state != ComputerDetails.State.ONLINE) ask(pc);
    }

    private static boolean usable(Activity activity, int paired, int tooFew) {
        if (!GameSplitSide.available(activity)) {
            Toast.makeText(activity, R.string.split_screen_unavailable, Toast.LENGTH_LONG).show();
            return false;
        }
        if (paired < 2) {
            Toast.makeText(activity, tooFew, Toast.LENGTH_LONG).show();
            return false;
        }
        return true;
    }

    private String sideName(int side) {
        boolean across = layout == SplitScreen.Layout.TOP_BOTTOM;
        return activity.getString(side == 0 ? (across ? R.string.split_screen_top : R.string.split_screen_left)
                : (across ? R.string.split_screen_bottom : R.string.split_screen_right));
    }

    /** The screen's own size, the long side first. */
    private int[] screenSize() {
        Display display = activity.getWindowManager().getDefaultDisplay();
        Point size = new Point();
        display.getRealSize(size);
        return new int[] {Math.max(size.x, size.y), Math.min(size.x, size.y)};
    }

    private int[] fullSize() {
        return resolution != null ? resolution : screenSize();
    }

    private String resolutionText() {
        if (resolution != null) return resolution[0] + " × " + resolution[1];
        int[] own = screenSize();
        return activity.getString(R.string.split_screen_resolution_own, own[0], own[1]);
    }

    private String shareText() {
        return activity.getString(R.string.split_screen_share_value, sideName(0), share, sideName(1), 100 - share);
    }

    private void fill() {
        showSides.clear();
        sheet.clearActions();
        sheet.setSubtitle(activity.getString(beforeStart == null ? R.string.split_screen_summary : R.string.split_screen_add_help));
        LinearLayout screen = sheet.addRowGroup();
        MenuRow layoutRow = sheet.addStatusRow(screen, activity.getString(R.string.home_view_layout),
                activity.getString(layout == SplitScreen.Layout.TOP_BOTTOM ? R.string.split_screen_top_bottom
                        : R.string.split_screen_side_by_side));
        layoutRow.setOnClickListener(v -> sheet.showActionPage(v, activity.getString(R.string.home_view_layout), () -> {
            sheet.setSubtitle(activity.getString(R.string.split_screen_layout_help));
            for (SplitScreen.Layout choice : SplitScreen.Layout.values()) {
                sheet.addChoice(activity.getString(choice == SplitScreen.Layout.TOP_BOTTOM ? R.string.split_screen_top_bottom
                        : R.string.split_screen_side_by_side), null, choice == layout).setOnClickListener(c -> {
                    layout = choice;
                    sheet.back();
                    fill();
                    // The page is drawn again for the sides' new names: a controller stays on this row, its first.
                    sheet.focusFirstAction();
                });
            }
        }));
        MenuRow resolutionRow = sheet.addStatusRow(screen, activity.getString(R.string.native_info_resolution), resolutionText());
        resolutionRow.setOnClickListener(v -> sheet.showActionPage(v, activity.getString(R.string.native_info_resolution), () -> {
            sheet.setSubtitle(activity.getString(R.string.split_screen_resolution_help));
            int[] own = screenSize();
            sheet.addChoice(activity.getString(R.string.split_screen_resolution_own, own[0], own[1]), null,
                    resolution == null).setOnClickListener(c -> {
                resolution = null;
                sheet.back();
                showBitrate.run();
                resolutionRow.setValue(resolutionText());
            });
            for (int[] size : RESOLUTIONS) {
                boolean current = resolution != null && resolution[0] == size[0] && resolution[1] == size[1];
                sheet.addChoice(size[0] + " × " + size[1], null, current).setOnClickListener(c -> {
                    resolution = size;
                    sheet.back();
                    showBitrate.run();
                    resolutionRow.setValue(resolutionText());
                });
            }
        }));
        addBitrate(screen);
        StepSlider slider = shareSlider(activity, share);
        android.widget.TextView shareValue = sheet.addSliderRow(screen, activity.getString(R.string.split_screen_share),
                shareText(), slider);
        slider.setOnPositionChangeListener((changed, position) -> {
            share = shareAt(position);
            shareValue.setText(shareText());
        });
        for (int side = 0; side < 2; side++) fillSide(side);
        sheet.setFirstAction(layoutRow);
        sheet.addPrimary(activity.getString(R.string.split_screen_start))
                .setOnClickListener(v -> start());
        sheet.show();
    }

    /** The whole screen's bitrate as Settings has a stream's: Automatic, or off, the same slider. */
    private void addBitrate(LinearLayout group) {
        android.widget.CompoundButton automatic = sheet.addSwitchRow(group,
                activity.getString(R.string.title_automatic_bitrate), bitrateKbps == 0);
        StepSlider slider = new StepSlider(activity);
        slider.setKeyStep(1);
        slider.setPositionText(position -> BitrateSlider.text(activity, BitrateSlider.kbps(position, pyrowave())));
        android.widget.TextView value = sheet.addSliderRow(group, activity.getString(R.string.native_info_bitrate), "", slider);
        View row = (View) slider.getParent();
        showBitrate = () -> {
            boolean pyrowave = pyrowave();
            slider.setMax(BitrateSlider.maxProgress(pyrowave));
            slider.setPosition(BitrateSlider.progress(shownKbps(), pyrowave));
            if (bitrateKbps != 0) bitrateKbps = BitrateSlider.kbps(slider.getPosition(), pyrowave);
            value.setText(BitrateSlider.text(activity, shownKbps()));
            row.setVisibility(bitrateKbps == 0 ? View.GONE : View.VISIBLE);
        };
        showBitrate.run();
        slider.setOnPositionChangeListener((changed, position) -> {
            bitrateKbps = BitrateSlider.kbps(position, pyrowave());
            value.setText(BitrateSlider.text(activity, bitrateKbps));
        });
        automatic.setOnClickListener(v -> {
            bitrateKbps = automatic.isChecked() ? 0 : shownKbps();
            showBitrate.run();
        });
    }

    /** Whether a side's settings choose PyroWave, whose bitrates go higher: the slider reaches them then, as in Settings. */
    private boolean pyrowave() {
        StreamProfiles.Snapshot profiles = StreamProfiles.load(activity);
        for (Side side : sides) {
            com.limelight.preferences.PreferenceConfiguration.FormatOption chosen =
                    side.profile == null ? null : profiles.valuesOrEmpty(side.profile).codec;
            if (chosen == null) chosen = com.limelight.preferences.PreferenceConfiguration.readPreferences(activity).videoFormat;
            if (chosen == com.limelight.preferences.PreferenceConfiguration.FormatOption.FORCE_PYROWAVE) return true;
        }
        return false;
    }

    /** The bitrate chosen, or what Automatic gives the whole screen: where the slider starts once it is turned off. */
    private int shownKbps() {
        if (bitrateKbps != 0) return bitrateKbps;
        int[] full = fullSize();
        return SplitScreen.survivorStream(full[0], full[1],
                com.limelight.preferences.PreferenceConfiguration.readPreferences(activity).fps, 0)[2];
    }

    /** The first side's share of the bitrate, 10 to 90 percent in steps of 5, as the setup and the Control Center have it. */
    public static StepSlider shareSlider(android.content.Context context, int share) {
        StepSlider slider = new StepSlider(context);
        slider.setMax((90 - 10) / 5);
        slider.setPosition((share - 10) / 5);
        slider.setKeyStep(1);
        return slider;
    }

    /** The share at a position of {@link #shareSlider}. */
    public static int shareAt(int position) {
        return 10 + position * 5;
    }

    /**
     * A PC picked for a side. With {@code trades}, the other side's PC trades places with this side's, its game and profile
     * with it: a PC plays on one side only, and there may be no third one to pick.
     */
    static void pick(Side[] sides, int index, ComputerDetails pc, boolean trades) {
        Side here = sides[index], there = sides[1 - index];
        if (here.pc != null && here.pc.uuid.equals(pc.uuid)) return;
        if (trades && there.pc != null && there.pc.uuid.equals(pc.uuid)) {
            ComputerDetails otherPc = here.pc;
            NvApp otherApp = here.app;
            String otherProfile = here.profile;
            here.app = there.app;
            here.profile = there.profile;
            there.pc = otherPc;
            there.app = otherApp;
            there.profile = otherProfile;
        } else {
            here.app = null;
        }
        here.pc = pc;
    }

    /** Asks {@code pc} for its games beside the UI and keeps them as the PC's own page does; null when it did not answer. */
    private void readGames(ComputerDetails pc, java.util.function.Consumer<List<NvApp>> then) {
        android.content.Context context = activity.getApplicationContext();
        new Thread(() -> {
            List<NvApp> read = null;
            try (NvHTTP http = new NvHTTP(ServerHelper.getCurrentAddressFromComputer(pc), pc.httpsPort, uniqueId, pc.serverCert,
                    com.limelight.binding.PlatformBinding.getCryptoProvider(context))) {
                read = keepGames(context, pc, http.getAppListRaw());
            } catch (java.io.IOException | org.xmlpull.v1.XmlPullParserException | RuntimeException e) {
                com.limelight.LimeLog.warning("Split screen: the PC's games could not be read: " + e);
            }
            List<NvApp> games = read;
            activity.runOnUiThread(() -> then.accept(games));
        }, "Split screen games").start();
    }

    /** Keeps a PC's list of games where every page of the app looks for it, and reads it. */
    static List<NvApp> keepGames(android.content.Context context, ComputerDetails pc, String raw)
            throws java.io.IOException, org.xmlpull.v1.XmlPullParserException {
        List<NvApp> games = NvHTTP.getAppListByReader(new java.io.StringReader(raw), pc.caps);
        pc.rawAppList = raw;
        try (java.io.OutputStream out = CacheHelper.openCacheFileForOutput(context.getCacheDir(), "applist", pc.uuid)) {
            CacheHelper.writeStringToOutputStream(out, raw);
        }
        return games;
    }

    private void fillSide(int index) {
        Side side = sides[index];
        sheet.addSection(sideName(index));
        LinearLayout group = sheet.addRowGroup();
        boolean fixed = index == 0 && beforeStart != null;
        MenuRow pcRow = sheet.addStatusRow(group, activity.getString(R.string.host_details_host), pcText(side));
        MenuRow gameRow = sheet.addStatusRow(group, activity.getString(R.string.audio_haptics_scene_game),
                side.app == null ? activity.getString(R.string.split_screen_pick_game) : side.app.getAppName());
        if (!fixed) {
            pcRow.setOnClickListener(v -> sheet.showActionPage(v, activity.getString(R.string.host_details_host), () -> {
                sheet.setSubtitle(activity.getString(R.string.split_screen_pc_help));
                Map<ComputerDetails, MenuRow> rows = new HashMap<>();
                for (ComputerDetails pc : pcs) {
                    boolean current = side.pc != null && side.pc.uuid.equals(pc.uuid);
                    MenuRow row = sheet.addChoice(pc.displayName(), offline(pc), current);
                    rows.put(pc, row);
                    row.setOnClickListener(c -> {
                        pick(sides, index, pc, beforeStart == null);
                        sheet.back();
                        showSides.forEach(Runnable::run);
                        // As on Home: a PC that is away is woken and waited for.
                        if (pc.state == ComputerDetails.State.OFFLINE) wake.wake(pc.uuid);
                    });
                }
                showPcs = () -> rows.forEach((pc, row) -> row.setValue(offline(pc)));
            }));
            gameRow.setOnClickListener(v -> {
                if (side.pc == null) {
                    pcRow.performClick();
                    return;
                }
                sheet.showActionPage(v, activity.getString(R.string.audio_haptics_scene_game), () -> {
                    sheet.setSubtitle(activity.getString(R.string.split_screen_game_help));
                    java.util.function.Consumer<List<NvApp>> showGames = apps -> {
                        for (NvApp app : apps) {
                            if (app.isControlAction()) continue;
                            boolean current = side.app != null && side.app.getAppId() == app.getAppId();
                            sheet.addChoice(app.getAppName(), null, current).setOnClickListener(c -> {
                                side.app = app;
                                sheet.back();
                                gameRow.setValue(app.getAppName());
                            });
                        }
                    };
                    List<NvApp> apps = ServerHelper.cachedAppList(activity, side.pc);
                    if (apps != null && !apps.isEmpty()) {
                        showGames.accept(apps);
                        return;
                    }
                    // This device never opened the PC's games: ask it now. The note is on this page only, so an
                    // answer after the page was left changes nothing on screen, and the next opening has the list.
                    android.widget.TextView note = sheet.addNote(sheet.addGroup(),
                            activity.getString(R.string.split_screen_reading_games), false);
                    readGames(side.pc, games -> {
                        if (!note.isAttachedToWindow()) return;
                        if (games == null) {
                            note.setText(R.string.native_error_unreachable);
                            return;
                        }
                        note.setVisibility(View.GONE);
                        showGames.accept(games);
                        sheet.focusFirstAction();
                    });
                });
            });
        }
        StreamProfiles.Snapshot profiles = StreamProfiles.load(activity);
        MenuRow profileRow = sheet.addStatusRow(group, activity.getString(R.string.profiles_subtitle), profileName(profiles, side));
        showSides.add(() -> {
            pcRow.setValue(pcText(side));
            gameRow.setValue(side.app == null ? activity.getString(R.string.split_screen_pick_game) : side.app.getAppName());
            profileRow.setValue(profileName(profiles, side));
        });
        profileRow.setOnClickListener(v -> sheet.showActionPage(v, activity.getString(R.string.profiles_subtitle), () -> {
            sheet.setSubtitle(activity.getString(R.string.split_screen_profile_help));
            sheet.addChoice(activity.getString(R.string.split_screen_profile_usual), null, side.profile == null).setOnClickListener(c -> {
                side.profile = null;
                sheet.back();
                showBitrate.run();
                profileRow.setValue(profileName(profiles, side));
            });
            for (Map.Entry<String, String> profile : profiles.names.entrySet()) {
                sheet.addChoice(profile.getValue(), null, profile.getKey().equals(side.profile)).setOnClickListener(c -> {
                    side.profile = profile.getKey();
                    sheet.back();
                    showBitrate.run();
                    profileRow.setValue(profileName(profiles, side));
                });
            }
        }));
        MenuRow outputRow = sheet.addStatusRow(group, activity.getString(R.string.split_screen_sound_output),
                choiceName(R.array.audio_output_device_names, R.array.audio_output_device_values, side.audioOutput));
        outputRow.setOnClickListener(v -> choose(v, outputRow, R.string.split_screen_sound_output,
                R.string.split_screen_sound_output_help, R.array.audio_output_device_names,
                R.array.audio_output_device_values, side.audioOutput, value -> side.audioOutput = value));
        MenuRow micRow = sheet.addStatusRow(group, activity.getString(R.string.stream_microphone),
                choiceName(R.array.mic_input_device_names, R.array.mic_input_device_values, side.microphone));
        micRow.setOnClickListener(v -> choose(v, micRow, R.string.stream_microphone,
                R.string.split_screen_microphone_help, R.array.mic_input_device_names,
                R.array.mic_input_device_values, side.microphone, value -> side.microphone = value));
    }

    private String profileName(StreamProfiles.Snapshot profiles, Side side) {
        String name = side.profile == null ? null : profiles.names.get(side.profile);
        return name != null ? name : activity.getString(R.string.split_screen_profile_usual);
    }

    private String choiceName(int names, int values, String value) {
        return choiceName(activity, names, values, value);
    }

    /** What the choice stored as {@code value} is called; the first one's name for a value there is no choice for. */
    static String choiceName(android.content.Context activity, int names, int values, String value) {
        String[] labels = activity.getResources().getStringArray(names);
        String[] keys = activity.getResources().getStringArray(values);
        for (int i = 0; i < keys.length && i < labels.length; i++) {
            if (keys[i].equals(value)) return labels[i];
        }
        return labels.length > 0 ? labels[0] : value;
    }

    private void choose(android.view.View opener, MenuRow row, int title, int help, int names, int values,
                        String current, java.util.function.Consumer<String> set) {
        sheet.showActionPage(opener, activity.getString(title), () -> {
            sheet.setSubtitle(activity.getString(help));
            String[] labels = activity.getResources().getStringArray(names);
            String[] keys = activity.getResources().getStringArray(values);
            for (int i = 0; i < keys.length && i < labels.length; i++) {
                String key = keys[i];
                String label = labels[i];
                sheet.addChoice(label, null, key.equals(current)).setOnClickListener(c -> {
                    set.accept(key);
                    sheet.back();
                    row.setValue(label);
                });
            }
        });
    }

    /** Who plays where at the start: the keyboard and mouse on the first side, the pads shared out by the shared rules. */
    private static String placedAtStart() {
        try {
            JSONArray present = new JSONArray();
            for (int id : android.view.InputDevice.getDeviceIds()) {
                if (ControllerHandler.isPlayerPad(android.view.InputDevice.getDevice(id))) present.put(id);
            }
            JSONObject answer = new JSONObject(NightjarPolicyJni.splitScreen(new JSONObject().put("op", "assign")
                    .put("present", present).toString()));
            return answer.getJSONArray("placed").toString();
        } catch (JSONException e) {
            return "[]";
        }
    }

    private boolean anyPad() {
        for (int id : android.view.InputDevice.getDeviceIds()) {
            if (ControllerHandler.isPlayerPad(android.view.InputDevice.getDevice(id))) return true;
        }
        return false;
    }

    private String refusal() {
        try {
            JSONObject answer = new JSONObject(NightjarPolicyJni.splitScreen(new JSONObject().put("op", "pair")
                    .put("first", sides[0].pc == null || sides[0].app == null ? JSONObject.NULL : sides[0].pc.uuid)
                    .put("second", sides[1].pc == null || sides[1].app == null ? JSONObject.NULL : sides[1].pc.uuid)
                    .toString()));
            if (answer.isNull("refusal")) return null;
            return activity.getString("same_pc".equals(answer.getString("refusal"))
                    ? R.string.split_screen_same_pc : R.string.split_screen_pick_both);
        } catch (JSONException e) {
            return activity.getString(R.string.split_screen_failed);
        }
    }

    private void start() {
        String refusal = refusal();
        if (refusal != null) {
            Toast.makeText(activity, refusal, Toast.LENGTH_LONG).show();
            return;
        }
        for (Side side : sides) {
            if (side.pc.state == ComputerDetails.State.OFFLINE || side.pc.activeAddress == null) {
                if (!wake.wake(side.pc.uuid)) {
                    Toast.makeText(activity, activity.getString(R.string.pair_pc_offline), Toast.LENGTH_LONG).show();
                }
                return;
            }
        }
        String placed = placedAtStart();
        boolean selector = anyPad();
        sheet.dismiss();
        if (beforeStart != null) beforeStart.run();
        ServerHelper.startSplitScreen(activity, new NvApp[] {sides[0].app, sides[1].app},
                new ComputerDetails[] {sides[0].pc, sides[1].pc}, uniqueId, intents -> {
                    for (int i = 0; i < 2; i++) {
                        Side side = sides[i];
                        intents[i].putExtra(SplitScreen.EXTRA_SIDE, i)
                                .putExtra(SplitScreen.EXTRA_LAYOUT, layout.key)
                                .putExtra(SplitScreen.EXTRA_SHARE, share)
                                .putExtra(SplitScreen.EXTRA_FULL_SIZE, fullSize())
                                .putExtra(SplitScreen.EXTRA_BITRATE, bitrateKbps)
                                .putExtra(SplitScreen.EXTRA_AUDIO_OUTPUT, side.audioOutput)
                                .putExtra(SplitScreen.EXTRA_MICROPHONE, side.microphone)
                                .putExtra(SplitScreen.EXTRA_PLACED, placed)
                                .putExtra(SplitScreen.EXTRA_SELECTOR, selector);
                        if (side.profile != null) intents[i].putExtra(SplitScreen.EXTRA_PROFILE, side.profile);
                    }
                    // The side already streaming resumes its game where it is.
                    if (beforeStart != null) intents[0].putExtra(Game.EXTRA_JOIN_RUNNING, true);
                    return intents[0].setClass(activity, GameSplitFirst.class)
                            .putExtra(GameSplitSide.EXTRA_SECOND, intents[1].setClass(activity, GameSplitSecond.class))
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                });
    }
}
