package com.limelight.console;

import android.app.Activity;
import android.view.View;
import android.view.ViewGroup;

import androidx.activity.ComponentActivity;

import com.limelight.R;

import java.util.List;

/**
 * The frame's PC picker on a page that has no PCs of its own: it names the PC Games shows, and a press lists the others. The one
 * picked opens with its games. Home and a library give the picker their own ({@link HostCapsule}).
 */
public final class PcPicker {
    private PcPicker() {
    }

    public static void attach(Activity activity) {
        View picker = activity.findViewById(R.id.home_pc);
        if (picker != null) picker.setTag(R.id.home_pc, new HostSheet[1]);
    }

    /** The page shows its own PC from here on. */
    static void own(View picker) {
        picker.setTag(R.id.home_pc, null);
    }

    public static void refresh(Activity activity) {
        View picker = activity.findViewById(R.id.home_pc);
        if (picker == null || !(picker.getTag(R.id.home_pc) instanceof HostSheet[])) return;
        HostSheet[] sheet = (HostSheet[]) picker.getTag(R.id.home_pc);
        ShellPc pc = ShellPc.shown(activity);
        HomeModel.HostCard card = pc == null ? null
                : new HomeModel.HostCard(pc.uuid, pc.name, pc.online ? HomeModel.HostLine.GAMES : HomeModel.HostLine.OFFLINE, 0, pc.online);
        HomeChrome.showHost(picker, card, v -> {
            List<HostSheet.Row> rows = ShellPc.rows();
            ViewGroup frame = activity.findViewById(R.id.glass_host);
            if (rows.isEmpty() || frame == null || !(activity instanceof ComponentActivity)) {
                HostCapsule.openLibrary(activity, card.uuid, card.name);
                return;
            }
            if (sheet[0] == null) sheet[0] = HostSheet.attach((ComponentActivity) activity, frame, picker);
            if (!sheet[0].isOpen()) sheet[0].show(rows, picked -> HostCapsule.openLibrary(activity, picked.uuid, picked.name));
        });
    }
}
