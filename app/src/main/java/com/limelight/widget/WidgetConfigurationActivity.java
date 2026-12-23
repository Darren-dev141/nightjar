/**
 * Configuration activity for {@link PcWidgetProvider}, letting users pick a paired PC and an
 * optional Quick Launch game to pin onto their Android home screen.
 *
 * Adapted in flow from Moonlight V+ (https://github.com/qiin2333/moonlight-vplus,
 * WidgetConfigurationActivity.kt, GPL-3.0).
 */
package com.limelight.widget;

import android.appwidget.AppWidgetManager;
import android.content.Intent;
import android.os.Bundle;
import android.widget.FrameLayout;
import android.widget.LinearLayout;

import com.limelight.PcView;
import com.limelight.R;
import com.limelight.computers.ComputerDatabaseManager;
import com.limelight.computers.HostCapabilityCache;
import com.limelight.computers.HostNames;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;
import com.limelight.nvstream.http.NvHTTP;
import com.limelight.preferences.RowPage;
import com.limelight.ui.NavigationDialogBuilder;
import com.limelight.ui.NightjarActivity;
import com.limelight.ui.RowGroup;
import com.limelight.ui.TopAppBar;
import com.limelight.utils.CacheHelper;
import com.limelight.utils.UiHelper;

import org.xmlpull.v1.XmlPullParserException;

import java.io.IOException;
import java.io.StringReader;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;

/**
 * Lets the user choose which paired PC (and optional Quick Launch app) a home-screen widget
 * controls, updating {@link PcWidgetProvider} and returning {@code RESULT_OK}.
 */
public class WidgetConfigurationActivity extends NightjarActivity {
    private int appWidgetId = AppWidgetManager.INVALID_APPWIDGET_ID;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        UiHelper.setLocale(this);
        super.onCreate(savedInstanceState);
        setResult(RESULT_CANCELED);

        Intent intent = getIntent();
        if (intent != null && intent.getExtras() != null) {
            appWidgetId = intent.getExtras().getInt(
                    AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID);
        }
        if (appWidgetId == AppWidgetManager.INVALID_APPWIDGET_ID) {
            finish();
            return;
        }

        FrameLayout content = com.limelight.preferences.SubPage.alone(this, R.string.widget_config_title, this::finish);
        List<ComputerDetails> computers = loadPairedComputers();
        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        RowPage page = new RowPage(column);
        if (computers.isEmpty()) {
            page.text(getText(R.string.widget_config_empty));
            page.button(page.buttons(), R.string.console_empty_open_hosts, true, () -> {
                startActivity(new Intent(this, PcView.class));
                finish();
            });
        } else {
            page.text(getText(R.string.widget_config_prompt));
            RowGroup rows = page.group(null);
            for (ComputerDetails pc : computers) {
                page.action(rows, pc.displayName(), null, page.open(rows), () -> chooseQuickLaunchApp(pc));
            }
        }
        TopAppBar.addScrollingBody(content, column);
        com.limelight.ui.SubPageFocus.apply(this, content);
        UiHelper.notifyNewRootView(this);
    }

    private List<ComputerDetails> loadPairedComputers() {
        List<ComputerDetails> all;
        ComputerDatabaseManager db = new ComputerDatabaseManager(this);
        try {
            all = new ArrayList<>(db.getAllComputers());
        } finally {
            db.close();
        }
        List<ComputerDetails> result = new ArrayList<>();
        for (ComputerDetails pc : all) {
            if (pc.uuid == null || pc.uuid.isEmpty()) {
                continue;
            }
            pc.alias = HostNames.get(this, pc.uuid);
            if (pc.serverCert != null) {
                result.add(pc);
            }
        }
        if (result.isEmpty()) {
            // Fall back to all saved computers if none have a cached cert yet.
            for (ComputerDetails pc : all) {
                if (pc.uuid != null && !pc.uuid.isEmpty()) {
                    result.add(pc);
                }
            }
        }
        result.sort(Comparator.comparing(pc -> String.valueOf(pc.displayName()), String.CASE_INSENSITIVE_ORDER));
        return result;
    }

    private void chooseQuickLaunchApp(ComputerDetails pc) {
        List<NvApp> cachedApps = loadCachedApps(pc.uuid);
        if (cachedApps.isEmpty()) {
            commitWidgetConfig(pc, null);
            return;
        }
        CharSequence[] labels = new CharSequence[cachedApps.size() + 1];
        labels[0] = getString(R.string.widget_quick_app_none);
        for (int i = 0; i < cachedApps.size(); i++) {
            labels[i + 1] = cachedApps.get(i).getAppName();
        }
        new NavigationDialogBuilder(this)
                .setTitle(R.string.widget_config_pick_app_title)
                .setItems(labels, (dialog, which) -> {
                    NvApp chosen = which == 0 ? null : cachedApps.get(which - 1);
                    commitWidgetConfig(pc, chosen);
                })
                .setNegativeButton(android.R.string.cancel, null)
                .show();
    }

    private List<NvApp> loadCachedApps(String uuid) {
        try {
            String raw = CacheHelper.readInputStreamToString(
                    CacheHelper.openCacheFileForInput(getCacheDir(), "applist", uuid));
            if (raw.isEmpty()) {
                return new ArrayList<>();
            }
            List<NvApp> apps = NvHTTP.getAppListByReader(
                    new StringReader(raw), HostCapabilityCache.load(this, uuid));
            apps.sort(Comparator.comparing(NvApp::getAppName, String.CASE_INSENSITIVE_ORDER));
            return apps;
        } catch (IOException | XmlPullParserException ignored) {
            return new ArrayList<>();
        }
    }

    void commitWidgetConfig(ComputerDetails pc, NvApp quickApp) {
        PcWidgetProvider.WidgetConfig config = new PcWidgetProvider.WidgetConfig(
                appWidgetId,
                pc.uuid,
                pc.displayName(),
                quickApp != null && quickApp.getAppId() > 0 ? Integer.toString(quickApp.getAppId()) : null,
                quickApp != null ? quickApp.getAppUuid() : null,
                quickApp != null ? quickApp.getAppName() : null
        );
        PcWidgetProvider.saveConfig(this, config);

        AppWidgetManager manager = AppWidgetManager.getInstance(this);
        PcWidgetProvider.updateAppWidget(this, manager, appWidgetId);

        Intent result = new Intent();
        result.putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, appWidgetId);
        setResult(RESULT_OK, result);
        finish();
    }
}
