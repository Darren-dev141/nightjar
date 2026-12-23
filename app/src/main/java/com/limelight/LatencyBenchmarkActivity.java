package com.limelight;

import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.media.AudioManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.Choreographer;
import android.view.Display;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.TextView;
import android.widget.Toast;

import com.limelight.ui.NightjarActivity;
import com.limelight.ui.RowGroup;

import com.limelight.ui.NavigationDialogBuilder;
import com.limelight.binding.video.DecoderBenchmark;
import com.limelight.preferences.GlPreferences;
import com.limelight.preferences.RowPage;
import com.limelight.preferences.SubPage;
import com.limelight.utils.DeviceResults;
import com.limelight.utils.HelpLauncher;
import com.limelight.utils.LatencyBenchmarkStats;
import com.limelight.utils.UiHelper;

/**
 * On-device latency benchmark activity measuring Choreographer frame pacing, handler timer
 * jitter, audio bursts, and video decoder timings.
 */
public class LatencyBenchmarkActivity extends NightjarActivity implements Choreographer.FrameCallback {
    private final Handler handler = new Handler(Looper.getMainLooper());
    private LatencyBenchmarkStats stats = new LatencyBenchmarkStats();
    private boolean running;
    private boolean measured;
    private long nextTimerMs;
    private long lastUpdateMs;
    /** The names of the measured rows, in the order of {@link LatencyBenchmarkStats}'s metrics. */
    private static final int[] METRICS = {R.string.latency_benchmark_frame, R.string.latency_benchmark_callback,
            R.string.latency_benchmark_input, R.string.latency_benchmark_timer};
    private TextView display, audio;
    private final TextView[] values = new TextView[METRICS.length];
    /** Says that the results were copied, which changes nothing else on screen. */
    private TextView note;
    private Button start;
    private final Runnable finishTest = this::stopTest;
    private final Runnable timer = new Runnable() {
        @Override public void run() {
            if (!running) return;
            long now = SystemClock.uptimeMillis();
            stats.add(LatencyBenchmarkStats.TIMER_DELAY, (now - nextTimerMs) * 1_000_000L);
            if (now - lastUpdateMs >= 500) {
                showResults();
                lastUpdateMs = now;
            }
            nextTimerMs = now + 100;
            handler.postAtTime(this, nextTimerMs);
        }
    };

    @Override protected void onCreate(Bundle savedInstanceState) {
        UiHelper.setLocale(this);
        super.onCreate(savedInstanceState);
        FrameLayout content = SubPage.alone(this, R.string.latency_benchmark_title, this::finish);
        android.view.View benchmark = getLayoutInflater().inflate(R.layout.latency_benchmark, content, false);
        content.addView(benchmark);
        addRows(benchmark.findViewById(R.id.benchmark_results));
        note = benchmark.findViewById(R.id.benchmark_note);
        start = benchmark.findViewById(R.id.benchmark_start);
        start.setOnClickListener(v -> {
            if (running) stopTest();
            else startTest();
        });
        benchmark.findViewById(R.id.benchmark_share).setOnClickListener(v -> showShareDialog());
        com.limelight.ui.SubPageFocus.apply(this, benchmark);
        UiHelper.notifyNewRootView(this);
        if (savedInstanceState != null && savedInstanceState.containsKey("stats_samples")) {
            stats.restore(savedInstanceState.getLongArray("stats_samples"),
                    savedInstanceState.getIntArray("stats_counts"),
                    savedInstanceState.getLong("stats_last_frame", -1));
            measured = savedInstanceState.getBoolean("measured", false);
        }
        showResults();
    }

    @Override protected void onSaveInstanceState(Bundle outState) {
        super.onSaveInstanceState(outState);
        outState.putBoolean("measured", measured);
        outState.putLongArray("stats_samples", stats.exportSamples());
        outState.putIntArray("stats_counts", stats.exportCounts());
        outState.putLong("stats_last_frame", stats.exportLastFrameNs());
    }

    private void startTest() {
        stats = new LatencyBenchmarkStats();
        running = true;
        measured = true;
        start.setText(R.string.latency_benchmark_stop);
        note.setVisibility(android.view.View.GONE);
        lastUpdateMs = SystemClock.uptimeMillis();
        nextTimerMs = lastUpdateMs + 100;
        handler.postAtTime(timer, nextTimerMs);
        handler.postDelayed(finishTest, 10000);
        Choreographer.getInstance().postFrameCallback(this);
        showResults();
    }

    private void stopTest() {
        if (!running) return;
        running = false;
        handler.removeCallbacks(timer);
        handler.removeCallbacks(finishTest);
        Choreographer.getInstance().removeFrameCallback(this);
        start.setText(R.string.latency_benchmark_start);
        showResults();
    }

    @Override public void doFrame(long frameTimeNanos) {
        if (!running) return;
        stats.frame(frameTimeNanos, System.nanoTime());
        Choreographer.getInstance().postFrameCallback(this);
    }

    private void recordInput(long eventTimeMs) {
        if (running) stats.add(LatencyBenchmarkStats.INPUT_AGE,
                (SystemClock.uptimeMillis() - eventTimeMs) * 1_000_000L);
    }

    @Override public boolean dispatchTouchEvent(MotionEvent event) {
        recordInput(event.getEventTime());
        return super.dispatchTouchEvent(event);
    }

    @Override public boolean dispatchGenericMotionEvent(MotionEvent event) {
        recordInput(event.getEventTime());
        return super.dispatchGenericMotionEvent(event);
    }

    @Override public boolean dispatchKeyEvent(KeyEvent event) {
        recordInput(event.getEventTime());
        return super.dispatchKeyEvent(event);
    }

    private float panelHz() {
        Display display = getWindowManager().getDefaultDisplay();
        return display.getMode().getRefreshRate();
    }

    private String audioProperty(String name) {
        return ((AudioManager) getSystemService(AUDIO_SERVICE)).getProperty(name);
    }

    /**
     * The audio output the device reports. One it does not report is said once, in words: its rate and buffer are numbers
     * with units, and "no data yet" in their place read as "no data yet Hz".
     */
    static String audioLine(android.content.Context context, String rate, String burst) {
        if (rate == null || burst == null) return context.getString(R.string.latency_benchmark_audio_unavailable);
        return context.getString(R.string.latency_benchmark_audio, rate, burst);
    }

    private void addRows(RowGroup rows) {
        RowPage page = new RowPage(rows);
        display = page.row(rows, "", null, null).findViewById(android.R.id.title);
        audio = page.row(rows, "", null, null).findViewById(android.R.id.title);
        for (int i = 0; i < METRICS.length; i++) {
            values[i] = page.row(rows, getString(METRICS[i]), getString(R.string.latency_unavailable), null).findViewById(android.R.id.summary);
            values[i].setFontFeatureSettings("tnum");
        }
    }

    private void showResults() {
        display.setText(getString(R.string.latency_benchmark_display, panelHz()));
        audio.setText(audioLine(this, audioProperty(AudioManager.PROPERTY_OUTPUT_SAMPLE_RATE),
                audioProperty(AudioManager.PROPERTY_OUTPUT_FRAMES_PER_BUFFER)));
        for (int metric = 0; metric < values.length; metric++) {
            double[] summary = stats.summary(metric);
            values[metric].setText(summary[0] == 0 ? getString(R.string.latency_unavailable) : getString(R.string.latency_values,
                    summary[1], summary[2], summary[3], (int) summary[0]));
        }
    }

    private void sayCopied() {
        note.setText(R.string.latency_benchmark_copied);
        note.setVisibility(android.view.View.VISIBLE);
    }

    private String exportResults() {
        DeviceResults results = new DeviceResults();
        results.appVersion = BuildConfig.VERSION_NAME;
        results.appBuild = BuildConfig.VERSION_CODE;
        results.manufacturer = Build.MANUFACTURER;
        results.model = Build.MODEL;
        results.codename = Build.DEVICE;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            results.socManufacturer = Build.SOC_MANUFACTURER;
            results.socModel = Build.SOC_MODEL;
        }
        results.hardware = Build.HARDWARE;
        results.board = Build.BOARD;
        results.androidRelease = Build.VERSION.RELEASE;
        results.sdk = Build.VERSION.SDK_INT;
        results.gpu = GlPreferences.readPreferences(this).glRenderer;
        DecoderBenchmark.addTo(this, results);
        if (measured) {
            DeviceResults.Latency latency = new DeviceResults.Latency();
            latency.panelHz = panelHz();
            latency.audioSampleRate = DeviceResults.Latency.audioProperty(
                    audioProperty(AudioManager.PROPERTY_OUTPUT_SAMPLE_RATE));
            latency.audioFramesPerBuffer = DeviceResults.Latency.audioProperty(
                    audioProperty(AudioManager.PROPERTY_OUTPUT_FRAMES_PER_BUFFER));
            for (int metric = 0; metric < latency.metrics.length; metric++) {
                latency.metrics[metric] = stats.summary(metric);
            }
            results.latency = latency;
        }
        return results.toJson();
    }

    private void showShareDialog() {
        String json = exportResults();
        android.view.View view = getLayoutInflater().inflate(R.layout.dialog_device_results, null);
        ((TextView) view.findViewById(R.id.device_results_message)).setText(
                getString(R.string.latency_benchmark_share_message) + "\n\n" + json);
        androidx.appcompat.app.AlertDialog dialog = new NavigationDialogBuilder(this)
                .setTitle(R.string.latency_benchmark_share_title)
                .setView(view)
                .create();
        view.findViewById(R.id.device_results_share).setOnClickListener(button -> {
            dialog.dismiss();
            Intent intent = new Intent(Intent.ACTION_SEND).setType("text/plain")
                    .putExtra(Intent.EXTRA_SUBJECT, getString(R.string.latency_benchmark_share_title))
                    .putExtra(Intent.EXTRA_TEXT, json);
            try {
                startActivity(Intent.createChooser(intent, getString(R.string.latency_benchmark_share)));
            } catch (ActivityNotFoundException | SecurityException e) {
                if (copyResults(json)) {
                    Toast.makeText(this, R.string.latency_benchmark_copied, Toast.LENGTH_LONG).show();
                    sayCopied();
                }
            }
        });
        view.findViewById(R.id.device_results_report_form).setOnClickListener(button -> {
            dialog.dismiss();
            if (copyResults(json)) {
                Toast.makeText(this, R.string.latency_benchmark_paste_hint, Toast.LENGTH_LONG).show();
            }
            HelpLauncher.launchUrl(this, DeviceResults.REPORT_FORM_URL);
        });
        view.findViewById(R.id.device_results_copy).setOnClickListener(button -> {
            dialog.dismiss();
            if (copyResults(json)) {
                sayCopied();
            }
        });
        UiHelper.showDialog(this, dialog);
        // Android 7.1 has no focusedByDefault. A remote still starts on Share, not on the results over it.
        android.view.View share = view.findViewById(R.id.device_results_share);
        if (!share.isInTouchMode()) share.requestFocus();
    }

    private boolean copyResults(String json) {
        ClipboardManager clipboard = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
        if (clipboard == null) return false;
        clipboard.setPrimaryClip(ClipData.newPlainText(getString(R.string.latency_benchmark_share_title), json));
        return true;
    }

    @Override protected void onPause() {
        stopTest();
        super.onPause();
    }
}
