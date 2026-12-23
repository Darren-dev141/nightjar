/**
 * "Choose picture": the sheet that gives a game another cover on this device. Automatic (the PC's cover, or the one looked
 * up), Nightjar's own tile, a picture from this device and, with the player's key, every cover SteamGridDB has. A screen
 * that offers it keeps one of these from its start on: the photo picker answers a screen Android made anew, too.
 */
package com.limelight.console;

import android.content.ActivityNotFoundException;
import android.graphics.Bitmap;
import android.net.Uri;
import android.os.Bundle;
import android.view.KeyEvent;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import androidx.activity.ComponentActivity;
import androidx.activity.result.ActivityResultLauncher;
import androidx.activity.result.PickVisualMediaRequest;
import androidx.activity.result.contract.ActivityResultContracts;
import androidx.lifecycle.DefaultLifecycleObserver;
import androidx.lifecycle.Lifecycle;
import androidx.lifecycle.LifecycleOwner;

import com.google.android.material.button.MaterialButton;
import com.limelight.LimeLog;
import com.limelight.R;
import com.limelight.grid.assets.ChosenPictures;
import com.limelight.nvstream.http.ComputerDetails;
import com.limelight.nvstream.http.NvApp;
import com.limelight.preferences.StreamSettings;
import com.limelight.ui.ActionSheet;
import com.limelight.ui.FieldLook;
import com.limelight.ui.GlassForm;
import com.limelight.ui.PageMetrics;
import com.limelight.ui.PictureCard;
import com.limelight.ui.TileGrid;
import com.limelight.utils.FrontendSync;
import com.limelight.utils.TvChannelHelper;

import org.json.JSONException;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.function.Consumer;

public final class PictureSheet {
    /** The screen a game's picture is chosen on. */
    public interface Screen {
        ComputerDetails host(String uuid);

        /** This device's name to the PCs, or null while they are not read yet. */
        String uniqueId();

        /** A game has another picture: whatever shows it is drawn again. */
        void onPictureChanged();
    }

    private static final String WAITING = "picture-from-device";
    private static final String KEY_SETTING = "game_info_steamgriddb";
    private static final int COLUMNS = 5, CARD_DP = 100;
    /** A picture is loaded a sheet ahead of what shows, and let go further away. */
    private static final float LOAD_WITHIN = 1f, KEEP_WITHIN = 2.5f;
    /** Choices are kept one after the other, also when their screen has gone. */
    private static final ExecutorService KEEPING = Executors.newSingleThreadExecutor(task -> {
        Thread thread = new Thread(task, "picture-choice");
        thread.setDaemon(true);
        return thread;
    });

    private final ComponentActivity activity;
    private final Screen screen;
    private final ActivityResultLauncher<PickVisualMediaRequest> photos;
    /** The game a picture of this device is being picked for. */
    private PictureChoice waiting;
    private Open open;

    public PictureSheet(ComponentActivity activity, Screen screen) {
        this.activity = activity;
        this.screen = screen;
        photos = activity.registerForActivityResult(new ActivityResultContracts.PickVisualMedia(), this::onPicked);
        activity.getSavedStateRegistry().registerSavedStateProvider(WAITING, () -> waiting == null ? new Bundle() : waiting.save());
        activity.getLifecycle().addObserver(new DefaultLifecycleObserver() {
            @Override public void onResume(LifecycleOwner owner) {
                if (open != null) open.onResume();
            }

            @Override public void onDestroy(LifecycleOwner owner) {
                if (open != null) open.sheet.dismiss();
            }
        });
    }

    /** Opens the sheet for a game. */
    public void open(PictureChoice choice) {
        if (open != null || activity.isFinishing() || activity.isDestroyed()) return;
        open = new Open(choice);
        open.sheet.show();
    }

    private void onPicked(Uri picture) {
        PictureChoice choice = waiting != null ? waiting
                : PictureChoice.restore(activity.getSavedStateRegistry().consumeRestoredStateForKey(WAITING));
        waiting = null;
        if (picture == null || choice == null) return;
        keep(choice, () -> {
            byte[] kept = CoverPicture.of(activity, picture);
            return choice.show(activity, kept);
        }, () -> say(R.string.picture_failed));
    }

    private void say(int text) {
        Toast.makeText(activity, text, Toast.LENGTH_LONG).show();
    }

    /** Makes a choice off the main thread; the screens and the exported games follow it. */
    private void keep(PictureChoice choice, Callable<Boolean> change, Runnable failed) {
        KEEPING.execute(() -> {
            boolean done = false;
            try {
                done = change.call();
            } catch (Exception | LinkageError | OutOfMemoryError e) {
                LimeLog.warning("A picture could not be chosen: " + e.getClass().getSimpleName());
            }
            boolean kept = done;
            activity.runOnUiThread(() -> {
                if (activity.isFinishing() || activity.isDestroyed()) return;
                if (!kept) {
                    failed.run();
                    return;
                }
                if (open != null) open.sheet.dismiss();
                choice.eachOn(screen::host, (host, app) -> {
                    FrontendSync.appListChanged(activity, host);
                    KEEPING.execute(() -> new TvChannelHelper(activity).pictureChanged(host, app));
                });
                screen.onPictureChanged();
            });
        });
    }

    /** The sheet while it shows. */
    private final class Open {
        final PictureChoice choice;
        final ActionSheet sheet;
        private final CoverSearch search;
        private final CoverLoaders loaders;
        private final LinearLayout covers;
        private final MaterialButton gameRow;
        private final List<CoverCard> cards = new ArrayList<>();
        private PictureCard automatic, tile;
        private String words = "";
        private Long steam;
        private List<GameInfoModel.FoundGame> games = new ArrayList<>();
        private GameInfoModel.FoundGame game;
        private TileGrid grid;
        /** Under the covers, why no more of them come at the moment. */
        private TextView late;
        private int nextPage;
        private boolean more, asking, needsKey;
        /** Count the searches and the lists of covers, so a late answer to an older one is dropped. */
        private int searches, lists;
        private PictureCard fetching;

        /** One cover of the list. */
        private final class CoverCard {
            final GameInfoModel.Cover cover;
            final PictureCard view;
            boolean wanted;

            CoverCard(GameInfoModel.Cover cover, PictureCard view) {
                this.cover = cover;
                this.view = view;
            }
        }

        Open(PictureChoice choice) {
            this.choice = choice;
            sheet = new ActionSheet(activity, activity.getString(R.string.picture_choose));
            // A long name takes a second line rather than the end of this one.
            sheet.subtitle().setSingleLine(false);
            sheet.subtitle().setMaxLines(2);
            sheet.setSubtitle(choice.title + " · " + activity.getString(R.string.picture_only_here));
            search = new CoverSearch(activity);
            String uniqueId = screen.uniqueId();
            loaders = uniqueId == null ? null : new CoverLoaders(activity, uniqueId, ConsoleHomeActivity.COVER_WIDTH_DP);
            addOwnChoices();
            sheet.addSection("SteamGridDB");
            gameRow = sheet.addPageAction(R.drawable.ic_glass_search, "");
            gameRow.setOnClickListener(v -> sheet.showActionPage(gameRow,
                    activity.getString(game == null ? R.string.picture_search_first : R.string.picture_search), this::fillSearch));
            // The focus ring around the row ends above the covers and words that come next.
            ((ViewGroup.MarginLayoutParams) ((View) gameRow.getParent()).getLayoutParams()).bottomMargin = PageMetrics.actionGap(activity);
            covers = sheet.addGroup();
            sheet.setOnScrolled(this::look);
            sheet.setOnClosed(this::closed);
            try {
                GameInfoModel.Cleaned known = GameInfoModel.clean(choice.title, choice.app().getGameId(), choice.app().getStoreSource(),
                        choice.app().getStoreId());
                words = known.clean;
                steam = known.steam;
            } catch (JSONException | LinkageError | RuntimeException e) {
                words = choice.title;
            }
            start();
        }

        private void closed() {
            search.close();
            if (loaders != null) loaders.release();
            open = null;
        }

        /** Back from Settings, perhaps with a key, or from another app. */
        void onResume() {
            if (needsKey && search.ready()) start();
            else look();
        }

        // What needs no key: the PC's picture, Nightjar's tile and this device's own pictures.

        private TileGrid newGrid(LinearLayout parent) {
            TileGrid grid = new TileGrid(activity, sheet.spacing() * 3 / 2, COLUMNS, CARD_DP);
            grid.setClipChildren(false);
            grid.setPadding(sheet.spacing(), sheet.spacing() / 2, sheet.spacing(), sheet.spacing());
            grid.setClipToPadding(false);
            parent.addView(grid, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));
            return grid;
        }

        private PictureCard addCard(TileGrid grid, int at, CharSequence name, boolean named) {
            PictureCard card = (PictureCard) LayoutInflater.from(sheet.getContext()).inflate(R.layout.picture_card, grid, false);
            card.setName(name, named);
            grid.addView(card, at);
            return card;
        }

        private PictureCard addChoice(TileGrid grid, int at, int name) {
            return addCard(grid, at, activity.getString(name), true);
        }

        private void addOwnChoices() {
            TileGrid grid = newGrid(sheet.addGroup());
            String now = choice.artKey(activity);
            ComputerDetails host = screen.host(choice.hostUuid());
            PictureCard first = null;
            if (ChosenPictures.isChosen(now) && !ChosenPictures.isOwnTile(now)) {
                first = addChoice(grid, 0, R.string.picture_chosen);
                first.setMarked(true);
                show(first, host, choice.app());
                first.setOnClickListener(v -> sheet.dismiss());
            }
            automatic = addChoice(grid, -1, R.string.picture_automatic);
            automatic.setMarked(!ChosenPictures.isChosen(now));
            automatic.setOnClickListener(v -> keep(choice, () -> choice.automatic(activity), () -> say(R.string.picture_not_kept)));
            if (loaders != null) loaders.setArtListener(app -> automatic.post(() -> offerTile(grid, false)));
            show(automatic, host, choice.automaticApp());
            offerTile(grid, ChosenPictures.isOwnTile(now));
            sheet.setFirstAction(first != null ? first : ChosenPictures.isOwnTile(now) ? tile : automatic);

            // A TV has no photos and nothing to pick them with.
            if (GlassForm.of(activity) == GlassForm.TELEVISION) return;
            PictureCard device = addChoice(grid, -1, R.string.picture_from_device);
            device.setSymbol(R.drawable.ic_picture);
            device.setOnClickListener(v -> pickPhoto());
        }

        /** Nightjar's tile is a choice of its own while it is the one shown, and where Automatic has a picture instead of it. */
        private void offerTile(TileGrid grid, boolean marked) {
            if (tile != null || !marked && loaders != null && automatic.tile().getVisibility() != View.GONE) return;
            tile = addChoice(grid, grid.indexOfChild(automatic) + 1, R.string.picture_own_tile);
            tile.setMarked(marked);
            tile.tile().setText(choice.title);
            tile.tile().setVisibility(View.VISIBLE);
            tile.setOnClickListener(v -> keep(choice, () -> choice.show(activity, null), () -> say(R.string.picture_not_kept)));
        }

        private void show(PictureCard card, ComputerDetails host, NvApp app) {
            if (loaders == null || host == null) {
                card.tile().setText(choice.title);
                card.tile().setVisibility(View.VISIBLE);
                return;
            }
            loaders.bind(loaders.coverHost(host, app, choice.source()), app, card.image(), card.tile());
        }

        private void pickPhoto() {
            waiting = choice;
            try {
                photos.launch(new PickVisualMediaRequest.Builder()
                        .setMediaType(ActivityResultContracts.PickVisualMedia.ImageOnly.INSTANCE).build());
            } catch (ActivityNotFoundException e) {
                waiting = null;
                say(R.string.picture_failed);
            }
        }

        // SteamGridDB: a game, then its covers, a page at a time.

        private void start() {
            needsKey = !search.ready();
            showGame(null);
            if (needsKey) {
                note(R.string.picture_no_key, false);
                addKeyRow(R.string.picture_add_key);
                return;
            }
            note(R.string.picture_searching, false);
            find(words, steam, answer -> {
                if (answer.trouble != null) {
                    showTrouble(answer.trouble, this::start);
                    return;
                }
                games = answer.got.games;
                if (answer.got.first == null) {
                    clearCovers();
                    String search = activity.getString(R.string.picture_search_first);
                    // "Desktop" finds games that only have the word in their name: they wait on the search page.
                    if (games.isEmpty()) sheet.setActionText(gameRow, search, activity.getString(R.string.picture_no_game, words));
                    else gameRow.setText(search);
                    showRow(true);
                } else {
                    showCovers(answer.got.first);
                }
            });
        }

        private void find(String words, Long steam, Consumer<GameInfoModel.Answer<GameInfoModel.FoundGames>> done) {
            int mine = ++searches;
            search.games(words, steam, answer -> {
                if (mine == searches) done.accept(answer);
            });
        }

        private void showRow(boolean shown) {
            ((View) gameRow.getParent()).setVisibility(shown ? View.VISIBLE : View.GONE);
        }

        /** The row that says whose covers show, and opens the search. */
        private void showGame(GameInfoModel.FoundGame shown) {
            game = shown;
            showRow(shown != null);
            if (shown != null) sheet.setActionText(gameRow, shown.label(), activity.getString(R.string.picture_search));
        }

        private void note(int text, boolean error) {
            note(activity.getString(text), error);
        }

        private void note(CharSequence text, boolean error) {
            clearCovers();
            sheet.addNote(covers, text, error);
        }

        /** Takes the list away, and what was still on its way for it. */
        private void clearCovers() {
            covers.removeAllViews();
            cards.clear();
            grid = null;
            late = null;
            asking = false;
            lists++;
        }

        private void addKeyRow(int label) {
            sheet.addAction(covers, R.drawable.ic_glass_settings, activity.getString(label))
                    .setOnClickListener(v -> {
                        needsKey = true;
                        StreamSettings.open(activity, null, KEY_SETTING);
                    });
        }

        private int words(GameInfoModel.Trouble trouble) {
            return trouble == GameInfoModel.Trouble.KEY ? R.string.picture_key_refused
                    : trouble == GameInfoModel.Trouble.OFFLINE ? R.string.picture_offline : R.string.picture_busy;
        }

        private void showTrouble(GameInfoModel.Trouble trouble, Runnable again) {
            note(words(trouble), true);
            if (trouble == GameInfoModel.Trouble.KEY) addKeyRow(R.string.picture_change_key);
            else sheet.addAction(covers, R.drawable.ic_refresh, activity.getString(R.string.library_retry)).setOnClickListener(v -> again.run());
        }

        private void showCovers(GameInfoModel.FoundGame shown) {
            showGame(shown);
            note(R.string.picture_searching, false);
            nextPage = 0;
            more = true;
            askPage();
        }

        private void askPage() {
            if (!more || asking || game == null) return;
            asking = true;
            int mine = lists;
            search.covers(game.id, nextPage, answer -> {
                if (mine != lists) return;
                if (answer.trouble != null && answer.trouble != GameInfoModel.Trouble.KEY && grid != null) {
                    // The covers already here stay. The page is asked for again after a pause, if it is still wanted then.
                    if (late == null) late = sheet.addNote(covers, "", true);
                    late.setText(words(answer.trouble));
                    covers.postDelayed(() -> {
                        if (mine != lists) return;
                        asking = false;
                        look();
                    }, answer.waitMs);
                    return;
                }
                asking = false;
                if (answer.trouble != null) {
                    showTrouble(answer.trouble, () -> showCovers(game));
                    return;
                }
                if (late != null) covers.removeView(late);
                late = null;
                nextPage++;
                more = answer.got.more;
                addCovers(answer.got.covers);
            });
        }

        private void addCovers(List<GameInfoModel.Cover> found) {
            if (grid == null) {
                if (found.isEmpty()) {
                    if (more) askPage();
                    else note(R.string.picture_no_covers, false);
                    return;
                }
                covers.removeAllViews();
                grid = newGrid(covers);
                sheet.addNote(covers, activity.getString(R.string.picture_credits), false);
                grid.addOnLayoutChangeListener((view, left, top, right, bottom, oldLeft, oldTop, oldRight, oldBottom) -> view.post(this::look));
            }
            for (GameInfoModel.Cover cover : found) {
                int number = cards.size() + 1;
                PictureCard view = addCard(grid, -1, cover.author == null ? activity.getString(R.string.picture_cover, number)
                        : activity.getString(R.string.picture_cover_by, number, cover.author), false);
                view.setOnClickListener(v -> choose(cover, view));
                cards.add(new CoverCard(cover, view));
            }
        }

        /** Loads what is in sight or near it, lets go what is far away, and asks for more near the end. */
        private void look() {
            if (grid == null || open != this || !activity.getLifecycle().getCurrentState().isAtLeast(Lifecycle.State.STARTED)) return;
            for (CoverCard card : cards) {
                float away = sheet.away(card.view);
                if (!card.wanted && away <= LOAD_WITHIN) {
                    card.wanted = true;
                    search.small(card.cover, art -> {
                        if (card.wanted) card.view.setArt(art);
                    });
                } else if (card.wanted && away > KEEP_WITHIN && away < Float.MAX_VALUE) {
                    card.wanted = false;
                    card.view.setArt(null);
                }
            }
            if (!cards.isEmpty() && sheet.away(cards.get(cards.size() - 1).view) <= LOAD_WITHIN) askPage();
        }

        private void choose(GameInfoModel.Cover cover, PictureCard card) {
            if (fetching != null) return;
            fetching = card;
            card.setBusy(true);
            search.whole(cover, picture -> {
                if (picture == null) {
                    fetching = null;
                    card.setBusy(false);
                    say(R.string.picture_failed);
                    return;
                }
                keep(choice, () -> choice.show(activity, picture), () -> {
                    fetching = null;
                    card.setBusy(false);
                    say(R.string.picture_not_kept);
                });
            });
        }

        // The page to search for another game on.

        private void fillSearch() {
            LinearLayout field = sheet.addGroup();
            EditText name = new EditText(sheet.getContext());
            name.setSingleLine(true);
            name.setHint(R.string.picture_search_name);
            name.setInputType(android.text.InputType.TYPE_CLASS_TEXT | android.text.InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
            name.setImeOptions(EditorInfo.IME_ACTION_SEARCH | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
            name.setText(words);
            name.setSelection(words.length());
            FieldLook.add(field, name);
            LinearLayout results = sheet.addGroup();
            sheet.setFirstAction(name);
            fillResults(results, games);
            name.setOnEditorActionListener((view, action, event) -> {
                // A real Enter key comes with its press, its repeats and its release.
                boolean start = event == null ? action == EditorInfo.IME_ACTION_SEARCH
                        : event.getAction() == KeyEvent.ACTION_DOWN && event.getRepeatCount() == 0;
                String typed = name.getText().toString().trim();
                if (start && !typed.isEmpty()) {
                    InputMethodManager keyboard = activity.getSystemService(InputMethodManager.class);
                    if (keyboard != null) keyboard.hideSoftInputFromWindow(name.getWindowToken(), 0);
                    searchFor(typed, results);
                }
                // Not taken, Android sends an Enter after the keyboard's search button, which would ask again.
                return start || event != null;
            });
        }

        private void searchFor(String typed, LinearLayout results) {
            results.removeAllViews();
            sheet.addNote(results, activity.getString(R.string.picture_searching), false);
            find(typed, null, answer -> {
                if (answer.trouble != null) {
                    results.removeAllViews();
                    sheet.addNote(results, activity.getString(words(answer.trouble)), true);
                    return;
                }
                // Only now: after a search that failed, the page still names the games it lists.
                words = typed;
                steam = null;
                games = answer.got.games;
                fillResults(results, games);
            });
        }

        private void fillResults(LinearLayout results, List<GameInfoModel.FoundGame> found) {
            results.removeAllViews();
            if (found.isEmpty()) sheet.addNote(results, activity.getString(R.string.picture_no_game, words), false);
            for (GameInfoModel.FoundGame one : found) {
                sheet.addAction(results, 0, one.label()).setOnClickListener(v -> {
                    sheet.back();
                    showCovers(one);
                });
            }
        }
    }
}
