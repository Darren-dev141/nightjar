package com.limelight.outside;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.app.SearchManager;
import android.content.Intent;
import android.content.pm.ProviderInfo;
import android.content.pm.ShortcutInfo;
import android.content.pm.ShortcutManager;
import android.database.Cursor;
import android.net.Uri;
import android.preference.PreferenceManager;

import com.limelight.PcView;
import com.limelight.ShortcutTrampoline;
import com.limelight.computers.ComputerDatabaseManager;
import com.limelight.console.AllGamesActivity;
import com.limelight.nativeapi.ConsoleRepository;
import com.limelight.nativeapi.ConsoleSnapshot;
import com.limelight.nativeapi.CachedAppListSource;
import com.limelight.nativeapi.HostEndpoint;
import com.limelight.nativeapi.NativeApiFixtures;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.PairingManager;
import com.limelight.nvstream.http.PlayLink;
import com.limelight.pin.PinGate;
import com.limelight.pin.PinStore;
import com.limelight.preferences.LinkGate;
import com.limelight.preferences.PairLinkActivity;
import com.limelight.utils.CacheHelper;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

/** Names of games leave the app only while the player lets them, and a press on one leads where the entry says. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 33, application = Application.class,
        shadows = com.limelight.PcViewLifecycleTest.NoNativeMoonBridge.class)
public class GamesOutsideTest {
    private static final String PC = "5d16bcc0-992e-4b09-a76c-9a94243015f8";
    private static final String HADES = "6f9619ff-8b86-d011-b42d-00c04fc964ff";
    private static final String CELESTE = "0b8e6f2e-58c1-4b0b-9d0f-3f1a4f1a2b3c";

    private Application app;
    private ComputerDetails pc;

    @Before
    public void setUp() throws Exception {
        app = RuntimeEnvironment.getApplication();
        forget();
        pc = new ComputerDetails();
        pc.uuid = PC;
        pc.name = "Tower";
        pc.manualAddress = new ComputerDetails.AddressTuple("192.0.2.2", 47989);
        pc.serverCert = NativeApiFixtures.certificate();
        ComputerDatabaseManager saved = new ComputerDatabaseManager(app);
        try {
            saved.updateComputer(pc);
        } finally {
            saved.close();
        }
        try (OutputStream out = CacheHelper.openCacheFileForOutput(app.getCacheDir(), "applist", PC)) {
            out.write(("<root status_code=\"200\">"
                    + "<App><AppTitle>Hades</AppTitle><ID>7</ID><UUID>" + HADES + "</UUID></App>"
                    + "<App><AppTitle>Celeste</AppTitle><ID>8</ID><UUID>" + CELESTE + "</UUID></App>"
                    + "</root>").getBytes(StandardCharsets.UTF_8));
        }
    }

    @After
    public void forget() {
        PinGate.resetForTests();
        PinStore.clearForTests(RuntimeEnvironment.getApplication());
        ConsoleRepository.resetForTests();
        ComputerDatabaseManager.resetForTests();
        GameSearchProvider.forget();
    }

    private void wanted(boolean on) {
        PreferenceManager.getDefaultSharedPreferences(app).edit().putBoolean(GamesOutside.PREF, on).commit();
    }

    private void pinLock() {
        PinStore store = new PinStore(app);
        ReflectionHelpers.callInstanceMethod(store, "setPinForTests",
                ReflectionHelpers.ClassParameter.from(byte[].class, "1234".getBytes(StandardCharsets.US_ASCII)),
                ReflectionHelpers.ClassParameter.from(int.class, 1));
        store.setMode(PinStore.Mode.STREAMS);
        PinGate.resetForTests();
    }

    private List<String[]> search(String words) {
        ProviderInfo info = new ProviderInfo();
        info.authority = "games.test";
        GameSearchProvider provider = Robolectric.buildContentProvider(GameSearchProvider.class).create(info).get();
        List<String[]> found = new ArrayList<>();
        try (Cursor answer = provider.query(Uri.parse("content://games.test/" + SearchManager.SUGGEST_URI_PATH_QUERY
                + "/" + Uri.encode(words) + "?limit=50"), null, null, null, null)) {
            while (answer.moveToNext()) {
                found.add(new String[]{
                        answer.getString(answer.getColumnIndexOrThrow(SearchManager.SUGGEST_COLUMN_TEXT_1)),
                        answer.getString(answer.getColumnIndexOrThrow(SearchManager.SUGGEST_COLUMN_TEXT_2)),
                        answer.getString(answer.getColumnIndexOrThrow(SearchManager.SUGGEST_COLUMN_INTENT_DATA))});
            }
        }
        return found;
    }

    private List<ShortcutInfo> iconGames() {
        List<ShortcutInfo> games = new ArrayList<>();
        for (ShortcutInfo info : app.getSystemService(ShortcutManager.class).getDynamicShortcuts()) {
            if (info.getId().startsWith(IconGames.PREFIX)) games.add(info);
        }
        return games;
    }

    @Test
    public void theSearchFindsNothingUntilThePlayerLetsIt() {
        assertTrue("off at first", search("hades").isEmpty());
        wanted(true);
        List<String[]> found = search("hades");
        assertEquals(1, found.size());
        assertEquals("Hades", found.get(0)[0]);
        assertEquals("a result says which PC has it", "Tower", found.get(0)[1]);
        assertEquals("the link only shows the game's page", PlayLink.make(PC, HADES, "Hades"), found.get(0)[2]);
        assertTrue("no words, no games", search(" ").isEmpty());
        wanted(false);
        assertTrue("each question looks at the switch again", search("hades").isEmpty());
    }

    @Test
    public void aPinLockTakesEveryNameAway() {
        wanted(true);
        ConsoleRepository.recordLaunch(app, PC, 7, "Hades", HADES, 1_700_000_000_000L);
        GamesOutside.sync(app);
        assertEquals(1, iconGames().size());

        pinLock();
        assertFalse(GamesOutside.allowed(app));
        assertTrue(search("hades").isEmpty());
        GamesOutside.sync(app);
        assertTrue(iconGames().isEmpty());
    }

    @Test
    public void aHiddenGameNeverShows() {
        wanted(true);
        ConsoleRepository.recordLaunch(app, PC, 7, "Hades", HADES, 1_700_000_000_000L);
        ConsoleSnapshot snapshot = ConsoleRepository.saved(app, Collections.singletonList(paired()));
        List<ConsoleSnapshot.Source> hades = new ArrayList<>();
        for (ConsoleSnapshot.Source source : snapshot.host(PC).sources) {
            if (source.title.equals("Hades")) hades.add(source);
        }
        assertEquals(1, hades.size());
        new ConsoleRepository(app.getFilesDir(), null, null, new CachedAppListSource(app.getCacheDir()),
                System::currentTimeMillis, null).setHidden(hades, true);

        assertTrue(search("hades").isEmpty());
        assertEquals(1, search("celeste").size());
        GamesOutside.sync(app);
        assertTrue(iconGames().isEmpty());
    }

    private ComputerDetails paired() {
        pc.pairState = PairingManager.PairState.PAIRED;
        pc.state = ComputerDetails.State.OFFLINE;
        return pc;
    }

    @Test
    public void theGamesPlayedLastStandUnderTheIconNewestFirst() {
        wanted(true);
        ConsoleRepository.recordLaunch(app, PC, 7, "Hades", HADES, 1_700_000_000_000L);
        ConsoleRepository.recordLaunch(app, PC, 8, "Celeste", CELESTE, 1_700_000_100_000L);
        GamesOutside.sync(app);
        List<ShortcutInfo> games = iconGames();
        assertEquals(2, games.size());
        for (ShortcutInfo info : games) {
            assertEquals(info.getRank() == 0 ? "Celeste" : "Hades", info.getShortLabel().toString());
            assertEquals(ShortcutTrampoline.class.getName(), info.getIntent().getComponent().getClassName());
        }
        wanted(false);
        GamesOutside.sync(app);
        assertTrue("the switch takes them back", iconGames().isEmpty());
    }

    private Intent[] next(Intent asked) {
        return GameSearchActivity.next(app, asked);
    }

    @Test
    public void aResultOnlyHandsItsLinkOn() {
        String link = PlayLink.make(PC, HADES, "Hades");
        Intent asked = new Intent(Intent.ACTION_VIEW, Uri.parse(link)).putExtra("start", true);
        Intent[] next = next(asked);
        assertEquals(1, next.length);
        assertEquals(PairLinkActivity.class.getName(), next[0].getComponent().getClassName());
        assertEquals(link, next[0].getDataString());
        assertNull("nothing else comes along from outside", next[0].getExtras());
        assertEquals("no other link", 0, next(new Intent(Intent.ACTION_VIEW, Uri.parse("https://example.org/"))).length);
        assertEquals("no pairing by this way", 0,
                next(new Intent(Intent.ACTION_VIEW, Uri.parse("rubylight://pair?pin=1234"))).length);
        assertEquals(0, next(new Intent("com.example.OTHER")).length);
    }

    @Test
    public void searchingOnNightjarOpensAllGamesWithTheWords() throws Exception {
        for (String action : Arrays.asList(Intent.ACTION_SEARCH, GameSearchActivity.VOICE_SEARCH)) {
            Intent asked = new Intent(action).putExtra(SearchManager.QUERY, "  hades ");
            Intent[] next = next(asked);
            assertEquals("the list of PCs has no search", 1, next.length);
            assertEquals(PcView.class.getName(), next[0].getComponent().getClassName());
        }
        // A saved library makes Home the first screen.
        NativeApiFixtures.FakeTransport transport = new NativeApiFixtures.FakeTransport();
        transport.reply("lounge", "library", NativeApiFixtures.ok(NativeApiFixtures.library("r",
                NativeApiFixtures.game("a", 11, "Hades", "steam:1", false))));
        transport.reply("lounge", "session", NativeApiFixtures.ok(NativeApiFixtures.IDLE));
        new ConsoleRepository(app.getFilesDir(), transport,
                computer -> HostEndpoint.of(computer, "unique", NativeApiFixtures.crypto()),
                new CachedAppListSource(app.getCacheDir()), System::currentTimeMillis, null)
                .refresh(Collections.singletonList(NativeApiFixtures.nativeHost("lounge", "Lounge", true)));
        Intent[] next = next(new Intent(Intent.ACTION_SEARCH).putExtra(SearchManager.QUERY, "  hades "));
        assertEquals(2, next.length);
        assertEquals(AllGamesActivity.class.getName(), next[1].getComponent().getClassName());
        assertEquals("hades", next[1].getStringExtra(AllGamesActivity.EXTRA_QUERY));

        Object stream = new Object();
        LinkGate.hold(stream);
        try {
            assertEquals("a stream is not left for a search", 0,
                    next(new Intent(Intent.ACTION_SEARCH).putExtra(SearchManager.QUERY, "hades")).length);
        } finally {
            LinkGate.release(stream, app);
        }
    }
}
