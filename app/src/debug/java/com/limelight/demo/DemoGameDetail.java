package com.limelight.demo;

import android.content.Context;
import android.content.Intent;
import android.widget.Toast;

import com.limelight.R;
import com.limelight.console.GameDetailActivity;
import com.limelight.console.GameInfo;
import com.limelight.nativeapi.ConsoleRepository;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.function.Consumer;

/** The game detail on the demo hosts: Play opens the demo stream, ending a game only says it is a demo. */
public final class DemoGameDetail extends GameDetailActivity {
    @Override protected void attachBaseContext(Context base) {
        super.attachBaseContext(new DemoContext(base));
    }

    @Override protected ConsoleRepository createRepository(String uniqueId) {
        return DemoConsole.repository(this);
    }

    /** Never a real packet from the demo; with "--ez asleep true" the Laptop answers a few seconds later. */
    @Override protected void sendWake(ComputerDetails computer) {
        DemoAsleep.wake(computer);
    }

    /** Made up like the games themselves, and only with "--ez facts true": without IGDB keys the real page has none. */
    @Override protected void lookUpFacts(GameInfo.Game game, Consumer<JSONObject> show) {
        if (!getIntent().getBooleanExtra("facts", false)) return;
        try {
            show.accept(new JSONObject()
                    .put("summary", "A courier crosses a drowned country with a radio, a paper map and one promise to keep. Every road can be "
                            + "taken, every tower climbed, and what you leave behind is still there when you come back. The weather turns with "
                            + "the seasons, the towns remember who helped them, and the last ferry waits for nobody. Play it alone, or share "
                            + "the road with a friend who carries the other half of the map and reads it a little differently than you do.")
                    .put("rating", 88.2).put("rating_count", 394200)
                    .put("aggregated_rating", 64.0).put("aggregated_rating_count", 142)
                    .put("release_year", 2024).put("publisher", "Lantern Row Interactive")
                    .put("genres", new JSONArray().put("Adventure").put("Role-playing (RPG)"))
                    .put("themes", new JSONArray().put("Open world").put("Survival"))
                    .put("time_to_beat", new JSONObject().put("length", "long").put("hastily", "31").put("normally", "58").put("completely", "120")));
        } catch (JSONException e) {
            throw new IllegalStateException(e);
        }
    }

    @Override protected void play(NvApp app, ComputerDetails computer) {
        startActivity(new Intent(this, DemoGameActivity.class).putExtra("state", "compact"));
    }

    @Override protected void end(NvApp app, ComputerDetails computer, Runnable onComplete) {
        runOnUiThread(() -> Toast.makeText(this, R.string.demo_offline, Toast.LENGTH_SHORT).show());
        if (onComplete != null) onComplete.run();
    }

    @Override protected void close(NvApp app, ComputerDetails computer, Consumer<Boolean> onDone) {
        runOnUiThread(() -> Toast.makeText(this, R.string.demo_offline, Toast.LENGTH_SHORT).show());
        onDone.accept(true);
    }
}
