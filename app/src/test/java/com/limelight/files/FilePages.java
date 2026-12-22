package com.limelight.files;

import android.view.View;

import org.robolectric.util.ReflectionHelpers;

import java.util.Collections;
import java.util.List;

/** Gives the page of files what a PC would have answered, for its pictures. */
public final class FilePages {
    private static final String LONG = "Holiday recordings from the living room, final cut with subtitles (2026-11-28).mkv";

    private FilePages() {
    }

    /** With transfers and files, some with long names, or with an empty folder. */
    public static void fill(FileTransferActivity page, boolean files) {
        FileTransferViews views = ReflectionHelpers.getField(page, "views");
        views.status.setVisibility(View.GONE);
        views.send.setVisibility(View.VISIBLE);
        views.send.setEnabled(true);
        views.refresh.setVisibility(View.VISIBLE);
        views.filesHeading.setVisibility(View.VISIBLE);
        views.folder.setVisibility(View.VISIBLE);
        List<FileRow> rows = !files ? Collections.emptyList() : FileRow.parse("["
                + row(1, "upload", LONG, "running", "\"done\":734003200,\"total\":2147483648")
                + "," + row(2, "download", "save-game.zip", "done", "\"done\":5242880,\"total\":5242880")
                + "," + row(3, "upload", "screenshots.zip", "failed", "\"problem\":\"no_space\",\"can_retry\":true") + "]");
        views.showTransfers(page.work, rows, id -> { }, row -> { });
        views.showFiles(RemoteFiles.parse("{\"ok\":{\"folder\":\"C:\\\\Users\\\\Player\\\\Downloads\\\\Nightjar\",\"free_bytes\":214748364800,"
                + "\"max_file_bytes\":68719476736,\"files\":[" + (files ? entry("save-game.zip", 5_242_880L) + "," + entry(LONG, 2_147_483_648L)
                + "," + entry("notes.txt", 1_204L) : "") + "]}}"), FileProblems.Access.READY, entry -> { });
    }

    private static String row(int id, String direction, String name, String state, String more) {
        return "{\"id\":" + id + ",\"direction\":\"" + direction + "\",\"name\":\"" + name + "\",\"local_name\":\"" + name
                + "\",\"size\":5242880,\"state\":\"" + state + "\"," + more + "}";
    }

    private static String entry(String name, long size) {
        return "{\"name\":\"" + name + "\",\"size\":" + size + ",\"modified_unix_ms\":1796000000000}";
    }
}
