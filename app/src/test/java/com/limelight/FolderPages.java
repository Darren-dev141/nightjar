package com.limelight;

import androidx.lifecycle.ViewModelProvider;

import com.limelight.nvstream.http.SharedFolders;

import org.robolectric.util.ReflectionHelpers;
import org.robolectric.util.ReflectionHelpers.ClassParameter;

import java.util.ArrayList;
import java.util.List;

/** Gives the page of shared folders what a PC would have answered, for its pictures and for the way of its focus. */
public final class FolderPages {
    private FolderPages() {
    }

    /** With folders, one with a long name, or with the answer that this device may open none. */
    public static void fill(FolderBrowserActivity page, boolean folders) {
        List<SharedFolders.Folder> list = new ArrayList<>();
        if (folders) {
            list.add(folder("Games", true));
            list.add(folder("Holiday recordings from the living room, final cuts with subtitles", false));
            list.add(folder("Music", false));
        }
        FolderBrowserActivity.FolderWork work = new ViewModelProvider(page).get(FolderBrowserActivity.FolderWork.class);
        work.loading = false;
        work.error = null;
        work.folders = list;
        work.changed.setValue(1L);
    }

    private static SharedFolders.Folder folder(String name, boolean writable) {
        return ReflectionHelpers.callConstructor(SharedFolders.Folder.class, ClassParameter.from(String.class, name),
                ClassParameter.from(String.class, name), ClassParameter.from(boolean.class, writable));
    }
}
