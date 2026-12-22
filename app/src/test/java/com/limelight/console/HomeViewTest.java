package com.limelight.console;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Application;
import android.content.SharedPreferences;
import android.preference.PreferenceManager;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

/** Home's view: each device's own look until one is chosen, what is stored, and the columns per card size. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 29, application = Application.class)
public class HomeViewTest {
    private SharedPreferences prefs;

    @Test
    public void collectionIsOfferedOnlyWithCollectionsAndStoredByName() {
        assertFalse(java.util.Arrays.asList(HomeView.offeredGroups(false)).contains(HomeView.Group.COLLECTION));
        assertTrue(java.util.Arrays.asList(HomeView.offeredGroups(true)).contains(HomeView.Group.COLLECTION));
        new HomeView(HomeView.Layout.ROWS, HomeView.Group.COLLECTION, HomeView.Size.MEDIUM).save(prefs);
        assertEquals("collection", prefs.getString(HomeView.KEY_GROUP, null));
        assertEquals(HomeView.Group.COLLECTION, HomeView.read(prefs, false).group);
        // The older values still read as before.
        prefs.edit().putString(HomeView.KEY_GROUP, "none").commit();
        assertEquals(HomeView.Group.NONE, HomeView.read(prefs, false).group);
    }

    @Test
    public void installationIsOfferedOnlyWithBothKindsOfGames() {
        assertFalse(java.util.Arrays.asList(HomeView.offeredGroups(true, false)).contains(HomeView.Group.INSTALLATION));
        assertEquals(java.util.Arrays.asList(HomeView.Group.STORE, HomeView.Group.TYPE, HomeView.Group.INSTALLATION,
                HomeView.Group.NONE), java.util.Arrays.asList(HomeView.offeredGroups(false, true)));
        new HomeView(HomeView.Layout.ROWS, HomeView.Group.INSTALLATION, HomeView.Size.MEDIUM).save(prefs);
        assertEquals("installation", prefs.getString(HomeView.KEY_GROUP, null));
        assertEquals(HomeView.Group.INSTALLATION, HomeView.read(prefs, false).group);
    }

    @Test
    public void theSortIsStoredByNameAndTitleAToZWithoutOne() {
        HomeView read = HomeView.read(prefs, false);
        assertEquals(HomeView.Sort.TITLE, read.sort);
        assertEquals(HomeView.Order.ASCENDING, read.order);
        assertTrue(read.byTitle());
        read.with(HomeView.Sort.PLAYTIME).with(HomeView.Order.DESCENDING).save(prefs);
        assertEquals("playtime", prefs.getString(HomeView.KEY_SORT, null));
        assertEquals("descending", prefs.getString(HomeView.KEY_ORDER, null));
        HomeView back = HomeView.read(prefs, true);
        assertEquals(HomeView.Sort.PLAYTIME, back.sort);
        assertEquals(HomeView.Order.DESCENDING, back.order);
        assertFalse(back.byTitle());
        // Host order persists and reads back by name.
        read.with(HomeView.Sort.HOST_ORDER).with(HomeView.Order.ASCENDING).save(prefs);
        assertEquals("host_order", prefs.getString(HomeView.KEY_SORT, null));
        assertEquals(HomeView.Sort.HOST_ORDER, HomeView.read(prefs, false).sort);
        assertFalse(HomeView.read(prefs, false).byTitle());
        // A value this version does not know keeps the default.
        prefs.edit().putString(HomeView.KEY_SORT, "rating").commit();
        assertEquals(HomeView.Sort.TITLE, HomeView.read(prefs, false).sort);
    }

    @Before
    public void setUp() {
        prefs = PreferenceManager.getDefaultSharedPreferences(RuntimeEnvironment.getApplication());
        prefs.edit().clear().commit();
    }

    @After
    public void tearDown() {
        prefs.edit().clear().commit();
    }

    @Test
    public void nothingStoredShowsShelvesByStoreEverywhere() {
        assertEquals(new HomeView(HomeView.Layout.ROWS, HomeView.Group.STORE, HomeView.Size.MEDIUM),
                HomeView.read(prefs, false));
        assertEquals(new HomeView(HomeView.Layout.ROWS, HomeView.Group.STORE, HomeView.Size.MEDIUM),
                HomeView.read(prefs, true));
    }

    @Test
    public void byTypeIsStoredAndReadBack() {
        new HomeView(HomeView.Layout.GRID, HomeView.Group.TYPE, HomeView.Size.SMALL).save(prefs);
        assertEquals("type", prefs.getString("home_view_group", null));
        assertEquals(HomeView.Group.TYPE, HomeView.read(prefs, true).group);
        // What earlier versions stored still reads as before.
        prefs.edit().putString("home_view_group", "none").commit();
        assertEquals(HomeView.Group.NONE, HomeView.read(prefs, true).group);
    }

    @Test
    public void theListIsStoredAndReadBack() {
        new HomeView(HomeView.Layout.LIST, HomeView.Group.STORE, HomeView.Size.MEDIUM).save(prefs);
        assertEquals("list", prefs.getString("home_view_layout", null));
        assertEquals(HomeView.Layout.LIST, HomeView.read(prefs, true).layout);
        assertEquals(HomeView.Layout.LIST, HomeView.read(prefs, false).layout);
    }

    @Test
    public void aSavedViewReadsBackOnEitherDevice() {
        HomeView chosen = new HomeView(HomeView.Layout.GRID, HomeView.Group.STORE, HomeView.Size.LARGE);
        chosen.save(prefs);
        assertEquals("grid", prefs.getString("home_view_layout", null));
        assertEquals("store", prefs.getString("home_view_group", null));
        assertEquals("large", prefs.getString("home_view_size", null));
        assertEquals(chosen, HomeView.read(prefs, true));
        assertEquals(chosen, HomeView.read(prefs, false));
    }

    @Test
    public void aValueThisVersionDoesNotKnowKeepsTheDefault() {
        prefs.edit().putString("home_view_layout", "carousel").putString("home_view_size", "SMALL").commit();
        HomeView view = HomeView.read(prefs, true);
        assertEquals(HomeView.Layout.ROWS, view.layout);
        assertEquals(HomeView.Group.STORE, view.group);
        assertEquals(HomeView.Size.SMALL, view.size);
    }

    @Test
    public void onePartChangesAtATime() {
        HomeView tv = HomeView.defaults(true);
        assertEquals(new HomeView(HomeView.Layout.GRID, HomeView.Group.STORE, HomeView.Size.MEDIUM),
                tv.with(HomeView.Layout.GRID));
        assertEquals(new HomeView(HomeView.Layout.ROWS, HomeView.Group.NONE, HomeView.Size.MEDIUM),
                tv.with(HomeView.Group.NONE));
        assertEquals(new HomeView(HomeView.Layout.ROWS, HomeView.Group.STORE, HomeView.Size.SMALL),
                tv.with(HomeView.Size.SMALL));
        assertEquals(tv, tv.with(HomeView.Size.MEDIUM));
    }

    @Test
    public void smallerCardsFitMoreColumns() {
        // A shelf's cover with its gap at the medium size, in a 411 dp phone's grid and a tablet's.
        int cover = 144;
        for (int width : new int[] {395, 836}) {
            int medium = HomeFocusManager.columnsFor(width, Math.round(cover * HomeView.Size.MEDIUM.scale));
            assertTrue(HomeFocusManager.columnsFor(width, Math.round(cover * HomeView.Size.SMALL.scale)) > medium);
            assertTrue(HomeFocusManager.columnsFor(width, Math.round(cover * HomeView.Size.LARGE.scale)) < medium);
        }
        assertEquals(3, HomeFocusManager.columnsFor(395, cover));
    }

    @Test
    public void aTvGridFitsAsManyPostersAsTheSizeAllowsAndAtLeastTwo() {
        assertEquals(8, HomeFocusManager.columnsFor(1800, 220));
        assertEquals(6, HomeFocusManager.columnsFor(1800, 286));
        assertEquals(2, HomeFocusManager.columnsFor(300, 286));
    }
}
