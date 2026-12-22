//! Studio-grade Obsidian Ruby On-Screen PC Virtual Keyboard overlay (Esc, F1–F12, Tab,
//! sticky & double-tap-locked Shift/Ctrl/Win/Alt modifiers, Arrows, Del/Home/End/PgUp/PgDn,
//! Full & Compact layouts, and full gamepad + mouse/touch navigation).
//!
//! Draws on an opaque/high-contrast Smoked Obsidian / Alabaster Mineral surface with zero
//! backdrop blur so stream frames never incur compositor overhead. Gamepad button legends
//! appear strictly when a controller is the active input source (never for mouse or touch).

use egui::{
    Align2, Color32, Context, CornerRadius, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    Vec2, pos2, vec2,
};

use crate::glyphs::{Face, Style};
use crate::strings::{en, tr};
use crate::theme::{Look, obsidian_ruby as ob, regular, semibold, text};

mod touch;

/// Windows virtual-key + Moonlight modifier event emitted by the On-Screen PC Keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcKeyEvent {
    pub vk: u16,
    pub down: bool,
    pub modifiers: u8,
    pub flags: u8,
}

pub const MOD_SHIFT: u8 = 0x01;
pub const MOD_CTRL: u8 = 0x02;
pub const MOD_ALT: u8 = 0x04;
pub const MOD_META: u8 = 0x08;
pub const MOD_EXTENDED: u8 = 0x10;

pub const VK_BACKSPACE: u16 = 0x08;
pub const VK_ENTER: u16 = 0x0D;
pub const VK_SPACE: u16 = 0x20;
pub const VK_LWIN: u16 = 0x5B;
pub const VK_LSHIFT: u16 = 0xA0;
pub const VK_LCTRL: u16 = 0xA2;
pub const VK_LALT: u16 = 0xA4;

/// Sticky one-shot / double-tap-locked modifier state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModifierState {
    #[default]
    Off,
    /// Latched for the next non-modifier key tap, then released automatically.
    Sticky,
    /// Locked across multiple taps until tapped again or released on close.
    Locked,
}

impl ModifierState {
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub const fn is_locked(self) -> bool {
        matches!(self, Self::Locked)
    }
}

/// Virtual keyboard layout density/layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PcKeyboardLayout {
    /// Complete 6-row PC keyboard: Esc, F1–F12, Del, number row, QWERTY, nav & arrows.
    #[default]
    Full,
    /// Large-key 4-row typing board for fast couch/handheld text entry.
    Compact,
}

impl PcKeyboardLayout {
    pub const fn toggle(self) -> Self {
        match self {
            Self::Full => Self::Compact,
            Self::Compact => Self::Full,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => tr("Standard"),
            Self::Compact => tr("Compact"),
        }
    }

    /// The rows with the groups of keys that `shown` leaves. A row's keys share its whole width, so
    /// the ones that stay fill it.
    fn rows(self, shown: KeyGroups) -> Vec<Vec<KeyDef>> {
        let mut rows = Vec::with_capacity(self.full_row_count());
        match self {
            Self::Full => {
                // The navigation keys are the extended ones, spread over the rows.
                let kept = |row: &[KeyDef]| -> Vec<KeyDef> {
                    row.iter()
                        .copied()
                        .filter(|key| shown.navigation || !key.extended)
                        .collect()
                };
                if shown.function {
                    rows.push(kept(ROW_FN));
                }
                if shown.numbers {
                    let mut row = kept(ROW_NUM);
                    if !shown.function {
                        row.insert(0, KEY_ESC);
                    }
                    rows.push(row);
                }
                rows.push(kept(ROW_TOP));
                let mut home = kept(ROW_MID);
                if !shown.navigation {
                    // Caps Lock's own place, which Home has here. Without a key there A would sit
                    // left of Q.
                    home.insert(0, KEY_CAPS);
                }
                rows.push(home);
                let mut bottom = kept(ROW_BOT);
                if !shown.numbers {
                    bottom.push(KEY_BACKSPACE);
                }
                rows.push(bottom);
                let mut space = kept(ROW_MOD);
                if !shown.function && shown.navigation {
                    // Del left with the function row; it joins the navigation keys right of Space.
                    let at = space.iter().position(|key| key.extended);
                    space.insert(at.unwrap_or(space.len()), KEY_DEL);
                }
                if !shown.function && !shown.numbers {
                    space.insert(0, KEY_ESC);
                }
                rows.push(space);
            }
            Self::Compact => {
                if shown.numbers {
                    rows.push(COMPACT_NUM.to_vec());
                }
                rows.push(COMPACT_TOP.to_vec());
                rows.push(COMPACT_MID.to_vec());
                let mut bottom = COMPACT_BOT.to_vec();
                if !shown.numbers {
                    bottom.push(KEY_BACKSPACE);
                }
                rows.push(bottom);
            }
        }
        rows
    }

    /// Whether the layout has keys of the group at all; its switch is offered only then.
    const fn has(self, group: KeyGroup) -> bool {
        matches!(self, Self::Full) || matches!(group, KeyGroup::Numbers)
    }

    const fn full_row_count(self) -> usize {
        match self {
            Self::Full => 6,
            Self::Compact => 4,
        }
    }

    /// The height of a key: with fewer rows the keyboard keeps its height as far as the tallest
    /// comfortable key allows, so the keys that stay get taller.
    fn row_height(self, screen_height: f32, gap: f32, rows: usize) -> f32 {
        let full = match self {
            Self::Full => (screen_height * 0.056).clamp(32.0, 48.0).round(),
            Self::Compact => (screen_height * 0.072).clamp(40.0, 56.0).round(),
        };
        if rows == self.full_row_count() {
            return full;
        }
        let height = full * self.full_row_count() as f32
            + gap * self.full_row_count().saturating_sub(rows) as f32;
        (height / rows as f32).min(MAX_ROW_HEIGHT).floor()
    }
}

/// How the rows of keys share the height: a key's height, its line's, and the space between lines.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RowFit {
    key: f32,
    line: f32,
    between: f32,
}

impl RowFit {
    /// The smallest a key and the space between lines get on a very short screen.
    const MIN_KEY: f32 = 18.0;
    const MIN_BETWEEN: f32 = 3.0;

    /// Unchanged where `rows` lines fit into `room`. On a phone on its side the space between the
    /// lines goes first, then the keys get lower, so the top of the keyboard stays on the screen.
    fn into_room(self, rows: usize, room: f32) -> Self {
        let (lines, gaps) = (rows as f32, rows.saturating_sub(1).max(1) as f32);
        if lines * self.line.max(self.key) + gaps * self.between <= room {
            return self;
        }
        let between = ((room - lines * self.key) / gaps).min(self.between);
        let (key, between) = if between >= Self::MIN_BETWEEN {
            (self.key, between)
        } else {
            let key = ((room - gaps * Self::MIN_BETWEEN) / lines).floor();
            (key.max(Self::MIN_KEY), Self::MIN_BETWEEN)
        };
        Self {
            key,
            line: key,
            between,
        }
    }
}

/// The space kept free below and above the keyboard, and its frame's margin at the top and bottom.
const BELOW: f32 = 10.0;
const ABOVE: f32 = 4.0;
const MARGIN_Y: i8 = 10;

/// The tallest a key gets, so a phone held upright does not draw narrow towers.
const MAX_ROW_HEIGHT: f32 = 56.0;

/// An optional group of keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyGroup {
    Function,
    Numbers,
    Navigation,
}

impl KeyGroup {
    pub const ALL: [Self; 3] = [Self::Function, Self::Numbers, Self::Navigation];

    /// The key legends on its switch, the same in every language.
    const fn legend(self) -> &'static str {
        match self {
            Self::Function => "F1–F12",
            Self::Numbers => "123",
            Self::Navigation => "← ↑ ↓ →",
        }
    }

    /// The setting's name, for a screen reader.
    fn name(self) -> &'static str {
        match self {
            Self::Function => tr("Show function keys"),
            Self::Numbers => tr("Show number row"),
            Self::Navigation => tr("Show navigation keys and arrows"),
        }
    }
}

/// Which optional groups of keys the keyboard shows. Android follows the same rule
/// (`PcKeyGroups.java`): letters, modifiers, Tab, Enter, Backspace, Space and Esc are always there.
/// - Without the function keys, Esc takes the left end of the number row, as on a compact keyboard.
/// - Without the number row, Backspace takes the right end of the bottom letter row, as on a phone.
/// - Without both, Esc takes the left end of the Space row, so no letter gets smaller for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyGroups {
    pub function: bool,
    pub numbers: bool,
    pub navigation: bool,
}

impl Default for KeyGroups {
    fn default() -> Self {
        Self {
            function: true,
            numbers: true,
            navigation: true,
        }
    }
}

impl KeyGroups {
    pub const fn from_settings(s: &crate::config::Settings) -> Self {
        Self {
            function: s.pc_keyboard_function_keys,
            numbers: s.pc_keyboard_number_row,
            navigation: s.pc_keyboard_navigation_keys,
        }
    }

    pub const fn store(self, s: &mut crate::config::Settings) {
        s.pc_keyboard_function_keys = self.function;
        s.pc_keyboard_number_row = self.numbers;
        s.pc_keyboard_navigation_keys = self.navigation;
    }

    pub const fn shows(self, group: KeyGroup) -> bool {
        match group {
            KeyGroup::Function => self.function,
            KeyGroup::Numbers => self.numbers,
            KeyGroup::Navigation => self.navigation,
        }
    }

    const fn toggled(mut self, group: KeyGroup) -> Self {
        match group {
            KeyGroup::Function => self.function = !self.function,
            KeyGroup::Numbers => self.numbers = !self.numbers,
            KeyGroup::Navigation => self.navigation = !self.navigation,
        }
        self
    }
}

/// Gamepad action routed into the On-Screen PC Keyboard while it is visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcGamepadAction {
    Up,
    Down,
    Left,
    Right,
    /// Confirm button (South on Xbox/PS, East when Nintendo layout is swapped): presses focused key.
    PressFocused,
    /// Back button (East on Xbox/PS, South when swapped): closes keyboard & releases all modifiers.
    Close,
    /// West button (X / Square): sends Backspace.
    Backspace,
    /// North button (Y / Triangle): sends Space.
    Space,
    /// Left Shoulder (LB / L1 / L): cycles Shift (`Off -> Sticky -> Locked -> Off`).
    ToggleShift,
    /// Right Shoulder (RB / R1 / R): toggles `Full` / `Compact` layout.
    SwitchLayout,
    /// Start / Menu / Options: sends Enter.
    Enter,
    /// View / Create / Minus: opens and closes the switches for the groups of keys.
    ChooseKeys,
}

/// Transition produced by [`PcKeyboardState::sync_text_field`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFieldAction {
    None,
    AutoOpen,
    AutoClose,
}

/// Runtime state of the On-Screen PC Keyboard overlay.
#[derive(Clone, Debug)]
pub struct PcKeyboardState {
    pub visible: bool,
    pub shift: ModifierState,
    pub ctrl: ModifierState,
    pub alt: ModifierState,
    pub meta: ModifierState,
    pub layout: PcKeyboardLayout,
    /// The groups of keys it shows; [`Self::set_shown`] changes them.
    shown: KeyGroups,
    /// The player changed `shown` here and the settings do not have it yet.
    shown_changed: bool,
    /// The switches for the groups are open, and a controller has this one selected.
    choosing: Option<KeyGroup>,
    pub focus_row: usize,
    pub focus_col: usize,
    /// Controller glyph style when a gamepad is the active input source; `None` for mouse/touch.
    pub pad_style: Option<Style>,
    /// Matches Nightjar's Nintendo face-button swap setting for hint captions.
    pub swap_face_buttons: bool,
    /// True when opened automatically in response to a host text-field focus notification.
    pub auto_opened: bool,
    /// Screen-space bounds of the keyboard panel on the last drawn frame.
    pub last_rect: Option<Rect>,
    closed_by_user: bool,
    last_text_field_focused: bool,
    /// The fingers on the keys.
    fingers: touch::Fingers,
}

impl Default for PcKeyboardState {
    fn default() -> Self {
        // 'G' on the home row.
        let (focus_row, focus_col) = (3, 5);
        Self {
            visible: false,
            shift: ModifierState::Off,
            ctrl: ModifierState::Off,
            alt: ModifierState::Off,
            meta: ModifierState::Off,
            layout: PcKeyboardLayout::Full,
            shown: KeyGroups::default(),
            shown_changed: false,
            choosing: None,
            focus_row,
            focus_col,
            pad_style: None,
            swap_face_buttons: false,
            auto_opened: false,
            last_rect: None,
            closed_by_user: false,
            last_text_field_focused: false,
            fingers: touch::Fingers::default(),
        }
    }
}

impl PcKeyboardState {
    /// Opens the keyboard, centering focus if out of range.
    pub fn open(&mut self, auto: bool) {
        self.visible = true;
        self.auto_opened = auto;
        self.closed_by_user = false;
        self.clamp_focus();
    }

    /// Closes the keyboard, releasing every latched or locked modifier cleanly.
    pub fn close(&mut self, out: &mut Vec<PcKeyEvent>) {
        self.release_modifiers(out);
        self.visible = false;
        self.auto_opened = false;
        self.choosing = None;
        self.last_rect = None;
    }

    fn rows(&self) -> Vec<Vec<KeyDef>> {
        self.layout.rows(self.shown)
    }

    /// Shows the given groups of keys. Every latched or locked modifier is let go first, as when the
    /// keyboard closes, so nothing stays pressed on the PC. The selection stays on its key wherever
    /// that went, or goes to the nearest one in the row that has its place counted from the bottom.
    pub fn set_shown(&mut self, shown: KeyGroups, out: &mut Vec<PcKeyEvent>) {
        if self.shown == shown {
            return;
        }
        self.release_modifiers(out);
        self.clamp_focus();
        let vk = self.focused_key_vk();
        let norm_x = self.focused_normalized_x();
        let from_bottom = self.rows().len() - self.focus_row;
        self.shown = shown;
        let rows = self.rows();
        let same_key = rows.iter().enumerate().find_map(|(row, keys)| {
            let col = keys.iter().position(|key| key.vk == vk)?;
            Some((row, col))
        });
        (self.focus_row, self.focus_col) = same_key.unwrap_or_else(|| {
            let row = rows.len().saturating_sub(from_bottom);
            (row, nearest_col_for_x(&rows[row], norm_x))
        });
    }

    fn toggle_group(&mut self, group: KeyGroup, out: &mut Vec<PcKeyEvent>) {
        self.set_shown(self.shown.toggled(group), out);
        self.shown_changed = true;
    }

    /// The groups of keys the player just chose here, once, for the settings.
    pub fn take_shown_change(&mut self) -> Option<KeyGroups> {
        std::mem::take(&mut self.shown_changed).then_some(self.shown)
    }

    fn offered_groups(&self) -> impl Iterator<Item = KeyGroup> + use<> {
        let layout = self.layout;
        KeyGroup::ALL
            .into_iter()
            .filter(move |&group| layout.has(group))
    }

    fn toggle_choosing(&mut self) {
        self.choosing = match self.choosing {
            Some(_) => None,
            None => self.offered_groups().next(),
        };
    }

    /// Returns `true` once if the user clicked the keyboard's Close button inside [`draw`].
    pub fn take_closed_by_user(&mut self) -> bool {
        std::mem::take(&mut self.closed_by_user)
    }

    /// Synchronizes Desktop auto-open / auto-close with host text-field focus notifications
    /// (`keyboard_follows_text_fields`) when SDL has no native OS on-screen keyboard.
    ///
    /// Never fights a manual close (the caller marks the host field dismissed on manual close),
    /// never closes a manually opened keyboard on `Lower`, and always releases held modifiers on
    /// auto-close.
    pub fn sync_text_field(
        &mut self,
        field_focused: bool,
        follow_enabled: bool,
        has_os_osk: bool,
        suppressed: bool,
        out: &mut Vec<PcKeyEvent>,
    ) -> TextFieldAction {
        let prev = self.last_text_field_focused;
        self.last_text_field_focused = field_focused;
        if has_os_osk || !follow_enabled {
            return TextFieldAction::None;
        }
        if field_focused && !prev && !self.visible && !suppressed {
            self.open(true);
            return TextFieldAction::AutoOpen;
        }
        if !field_focused && prev && self.visible && self.auto_opened {
            self.close(out);
            return TextFieldAction::AutoClose;
        }
        TextFieldAction::None
    }

    /// Current Moonlight modifier bitmask (`Shift | Ctrl | Alt | Meta`).
    pub fn modifiers(&self) -> u8 {
        let mut m = 0u8;
        if self.shift.is_active() {
            m |= MOD_SHIFT;
        }
        if self.ctrl.is_active() {
            m |= MOD_CTRL;
        }
        if self.alt.is_active() {
            m |= MOD_ALT;
        }
        if self.meta.is_active() {
            m |= MOD_META;
        }
        m
    }

    pub fn modifier_state(&self, vk: u16) -> ModifierState {
        match vk {
            VK_LSHIFT => self.shift,
            VK_LCTRL => self.ctrl,
            VK_LALT => self.alt,
            VK_LWIN => self.meta,
            _ => ModifierState::Off,
        }
    }

    fn modifier_slot(&mut self, vk: u16) -> Option<&mut ModifierState> {
        match vk {
            VK_LSHIFT => Some(&mut self.shift),
            VK_LCTRL => Some(&mut self.ctrl),
            VK_LALT => Some(&mut self.alt),
            VK_LWIN => Some(&mut self.meta),
            _ => None,
        }
    }

    /// Cycles a modifier through `Off -> Sticky -> Locked -> Off`, emitting key-down on
    /// `Off -> Sticky` and key-up on `Locked -> Off`.
    pub fn toggle_modifier(&mut self, vk: u16, out: &mut Vec<PcKeyEvent>) {
        let Some(slot) = self.modifier_slot(vk) else {
            return;
        };
        let next = match *slot {
            ModifierState::Off => ModifierState::Sticky,
            ModifierState::Sticky => ModifierState::Locked,
            ModifierState::Locked => ModifierState::Off,
        };
        *slot = next;
        match next {
            ModifierState::Sticky => out.push(PcKeyEvent {
                vk,
                down: true,
                modifiers: self.modifiers(),
                flags: 0,
            }),
            ModifierState::Locked => {
                // Modifier key is already held down on the host from the Sticky transition.
            }
            ModifierState::Off => out.push(PcKeyEvent {
                vk,
                down: false,
                modifiers: self.modifiers(),
                flags: 0,
            }),
        }
    }

    /// Emits a key tap (down + up) with currently active modifiers, then releases one-shot
    /// `Sticky` modifiers while preserving any `Locked` modifiers (e.g. Shift Lock).
    pub fn tap_key(&mut self, vk: u16, extended: bool, out: &mut Vec<PcKeyEvent>) {
        let mods = self.modifiers() | if extended { MOD_EXTENDED } else { 0 };
        out.push(PcKeyEvent {
            vk,
            down: true,
            modifiers: mods,
            flags: 0,
        });
        out.push(PcKeyEvent {
            vk,
            down: false,
            modifiers: mods,
            flags: 0,
        });
        self.release_sticky_modifiers(out);
    }

    /// Releases only one-shot `Sticky` modifiers (leaving `Locked` modifiers intact).
    pub fn release_sticky_modifiers(&mut self, out: &mut Vec<PcKeyEvent>) {
        for vk in [VK_LSHIFT, VK_LCTRL, VK_LALT, VK_LWIN] {
            if self.modifier_state(vk) == ModifierState::Sticky {
                if let Some(slot) = self.modifier_slot(vk) {
                    *slot = ModifierState::Off;
                }
                out.push(PcKeyEvent {
                    vk,
                    down: false,
                    modifiers: self.modifiers(),
                    flags: 0,
                });
            }
        }
    }

    /// Unconditionally releases every active modifier (`Sticky` and `Locked`) and what fingers hold.
    pub fn release_modifiers(&mut self, out: &mut Vec<PcKeyEvent>) {
        self.lift_all(out);
        for vk in [VK_LSHIFT, VK_LCTRL, VK_LALT, VK_LWIN] {
            if self.modifier_state(vk).is_active() {
                if let Some(slot) = self.modifier_slot(vk) {
                    *slot = ModifierState::Off;
                }
                out.push(PcKeyEvent {
                    vk,
                    down: false,
                    modifiers: self.modifiers(),
                    flags: 0,
                });
            }
        }
    }

    /// Switches between [`PcKeyboardLayout::Full`] and [`PcKeyboardLayout::Compact`],
    /// preserving proportional focus position cleanly.
    pub fn set_layout(&mut self, layout: PcKeyboardLayout) {
        if self.layout == layout {
            return;
        }
        let norm_x = self.focused_normalized_x();
        let old_rows = self.rows().len();
        self.layout = layout;
        if self.choosing.is_some_and(|group| !layout.has(group)) {
            self.choosing = self.offered_groups().next();
        }
        let new_rows = self.rows();
        self.focus_row = if old_rows <= 1 {
            0
        } else {
            ((self.focus_row * (new_rows.len() - 1) + (old_rows - 1) / 2) / (old_rows - 1))
                .min(new_rows.len() - 1)
        };
        self.focus_col = nearest_col_for_x(&new_rows[self.focus_row], norm_x);
    }

    pub fn toggle_layout(&mut self) {
        self.set_layout(self.layout.toggle());
    }

    /// Processes a gamepad navigation or shortcut action. Returns `true` if the keyboard closed.
    pub fn handle_gamepad_action(
        &mut self,
        action: PcGamepadAction,
        out: &mut Vec<PcKeyEvent>,
    ) -> bool {
        if !self.visible {
            return false;
        }
        self.clamp_focus();
        if let Some(group) = self.choosing {
            // The switches take the controller until they close. Left and right stop at the ends.
            match action {
                PcGamepadAction::Left => {
                    self.choosing = self
                        .offered_groups()
                        .take_while(|&offered| offered != group)
                        .last()
                        .or(Some(group));
                }
                PcGamepadAction::Right => {
                    self.choosing = self
                        .offered_groups()
                        .skip_while(|&offered| offered != group)
                        .nth(1)
                        .or(Some(group));
                }
                PcGamepadAction::PressFocused => self.toggle_group(group, out),
                PcGamepadAction::Down | PcGamepadAction::Close | PcGamepadAction::ChooseKeys => {
                    self.choosing = None;
                }
                PcGamepadAction::SwitchLayout => self.toggle_layout(),
                PcGamepadAction::Up
                | PcGamepadAction::Backspace
                | PcGamepadAction::Space
                | PcGamepadAction::ToggleShift
                | PcGamepadAction::Enter => {}
            }
            return false;
        }
        let rows = self.rows();
        match action {
            PcGamepadAction::Up => {
                let norm_x = self.focused_normalized_x();
                self.focus_row = if self.focus_row == 0 {
                    rows.len() - 1
                } else {
                    self.focus_row - 1
                };
                self.focus_col = nearest_col_for_x(&rows[self.focus_row], norm_x);
                false
            }
            PcGamepadAction::Down => {
                let norm_x = self.focused_normalized_x();
                self.focus_row = (self.focus_row + 1) % rows.len();
                self.focus_col = nearest_col_for_x(&rows[self.focus_row], norm_x);
                false
            }
            PcGamepadAction::Left => {
                let len = rows[self.focus_row].len();
                self.focus_col = if self.focus_col == 0 {
                    len - 1
                } else {
                    self.focus_col - 1
                };
                false
            }
            PcGamepadAction::Right => {
                let len = rows[self.focus_row].len();
                self.focus_col = (self.focus_col + 1) % len;
                false
            }
            PcGamepadAction::PressFocused => {
                let key = rows[self.focus_row][self.focus_col];
                if key.is_mod {
                    self.toggle_modifier(key.vk, out);
                } else {
                    self.tap_key(key.vk, key.extended, out);
                }
                false
            }
            PcGamepadAction::Close => {
                self.close(out);
                true
            }
            PcGamepadAction::Backspace => {
                self.tap_key(VK_BACKSPACE, false, out);
                false
            }
            PcGamepadAction::Space => {
                self.tap_key(VK_SPACE, false, out);
                false
            }
            PcGamepadAction::ToggleShift => {
                self.toggle_modifier(VK_LSHIFT, out);
                false
            }
            PcGamepadAction::SwitchLayout => {
                self.toggle_layout();
                false
            }
            PcGamepadAction::Enter => {
                self.tap_key(VK_ENTER, false, out);
                false
            }
            PcGamepadAction::ChooseKeys => {
                self.toggle_choosing();
                false
            }
        }
    }

    /// Virtual-key code of the currently focused keycap.
    pub fn focused_key_vk(&self) -> u16 {
        let rows = self.rows();
        let r = self.focus_row.min(rows.len() - 1);
        let c = self.focus_col.min(rows[r].len() - 1);
        rows[r][c].vk
    }

    /// Returns `true` if `pos` (in logical egui points) lies inside the drawn keyboard panel.
    pub fn contains_pointer(&self, pos: Pos2) -> bool {
        self.visible && self.last_rect.is_some_and(|r| r.contains(pos))
    }

    fn clamp_focus(&mut self) {
        let rows = self.rows();
        self.focus_row = self.focus_row.min(rows.len() - 1);
        let len = rows[self.focus_row].len();
        if self.focus_col >= len {
            self.focus_col = len.saturating_sub(1);
        }
    }

    fn focused_normalized_x(&self) -> f32 {
        let rows = self.rows();
        let row = &rows[self.focus_row.min(rows.len() - 1)];
        let col = self.focus_col.min(row.len() - 1);
        let total: f32 = row.iter().map(|k| k.weight).sum();
        if total <= 0.0 {
            return 0.5;
        }
        let before: f32 = row[..col].iter().map(|k| k.weight).sum();
        (before + row[col].weight * 0.5) / total
    }
}

fn nearest_col_for_x(row: &[KeyDef], target_x: f32) -> usize {
    let total: f32 = row.iter().map(|k| k.weight).sum();
    if total <= 0.0 || row.is_empty() {
        return 0;
    }
    let mut cursor = 0.0f32;
    let mut best_col = 0usize;
    let mut best_dist = f32::MAX;
    for (idx, key) in row.iter().enumerate() {
        let start = cursor / total;
        let end = (cursor + key.weight) / total;
        if target_x >= start && target_x <= end {
            return idx;
        }
        let center = (start + end) * 0.5;
        let dist = (center - target_x).abs();
        if dist < best_dist {
            best_dist = dist;
            best_col = idx;
        }
        cursor += key.weight;
    }
    best_col
}

#[derive(Clone, Copy)]
struct KeyDef {
    label: &'static str,
    shifted: Option<&'static str>,
    vk: u16,
    weight: f32,
    is_mod: bool,
    extended: bool,
    special: bool,
}

const fn ka(lower: &'static str, upper: &'static str, vk: u16) -> KeyDef {
    KeyDef {
        label: lower,
        shifted: Some(upper),
        vk,
        weight: 1.0,
        is_mod: false,
        extended: false,
        special: false,
    }
}

const fn ks(label: &'static str, shifted: &'static str, vk: u16, weight: f32) -> KeyDef {
    KeyDef {
        label,
        shifted: Some(shifted),
        vk,
        weight,
        is_mod: false,
        extended: false,
        special: false,
    }
}

const fn kfn(label: &'static str, vk: u16) -> KeyDef {
    KeyDef {
        label,
        shifted: None,
        vk,
        weight: 1.0,
        is_mod: false,
        extended: false,
        special: true,
    }
}

const fn kw(label: &'static str, vk: u16, weight: f32) -> KeyDef {
    KeyDef {
        label,
        shifted: None,
        vk,
        weight,
        is_mod: false,
        extended: false,
        special: true,
    }
}

const fn kspace(weight: f32) -> KeyDef {
    KeyDef {
        label: en("Space"),
        shifted: None,
        vk: VK_SPACE,
        weight,
        is_mod: false,
        extended: false,
        special: false,
    }
}

const fn km(label: &'static str, vk: u16, weight: f32) -> KeyDef {
    KeyDef {
        label,
        shifted: None,
        vk,
        weight,
        is_mod: true,
        extended: false,
        special: true,
    }
}

const fn ke(label: &'static str, vk: u16, weight: f32) -> KeyDef {
    KeyDef {
        label,
        shifted: None,
        vk,
        weight,
        is_mod: false,
        extended: true,
        special: true,
    }
}

const KEY_ESC: KeyDef = kw("Esc", 0x1B, 1.3);
const KEY_DEL: KeyDef = ke(en("Del"), 0x2E, 1.3);
const KEY_BACKSPACE: KeyDef = kw("⌫", VK_BACKSPACE, 1.6);
/// Only where Home is hidden: the full keyboard has no room for it.
const KEY_CAPS: KeyDef = kw("Caps", 0x14, 1.5);

const ROW_FN: &[KeyDef] = &[
    KEY_ESC,
    kfn("F1", 0x70),
    kfn("F2", 0x71),
    kfn("F3", 0x72),
    kfn("F4", 0x73),
    kfn("F5", 0x74),
    kfn("F6", 0x75),
    kfn("F7", 0x76),
    kfn("F8", 0x77),
    kfn("F9", 0x78),
    kfn("F10", 0x79),
    kfn("F11", 0x7A),
    kfn("F12", 0x7B),
    KEY_DEL,
];

const ROW_NUM: &[KeyDef] = &[
    ks("`", "~", 0xC0, 1.0),
    ks("1", "!", 0x31, 1.0),
    ks("2", "@", 0x32, 1.0),
    ks("3", "#", 0x33, 1.0),
    ks("4", "$", 0x34, 1.0),
    ks("5", "%", 0x35, 1.0),
    ks("6", "^", 0x36, 1.0),
    ks("7", "&", 0x37, 1.0),
    ks("8", "*", 0x38, 1.0),
    ks("9", "(", 0x39, 1.0),
    ks("0", ")", 0x30, 1.0),
    ks("-", "_", 0xBD, 1.0),
    ks("=", "+", 0xBB, 1.0),
    KEY_BACKSPACE,
];

const ROW_TOP: &[KeyDef] = &[
    kw("Tab", 0x09, 1.4),
    ka("q", "Q", 0x51),
    ka("w", "W", 0x57),
    ka("e", "E", 0x45),
    ka("r", "R", 0x52),
    ka("t", "T", 0x54),
    ka("y", "Y", 0x59),
    ka("u", "U", 0x55),
    ka("i", "I", 0x49),
    ka("o", "O", 0x4F),
    ka("p", "P", 0x50),
    ks("[", "{", 0xDB, 1.0),
    ks("]", "}", 0xDD, 1.0),
    ks("\\", "|", 0xDC, 1.2),
];

const ROW_MID: &[KeyDef] = &[
    ke(en("Home"), 0x24, 1.5),
    ka("a", "A", 0x41),
    ka("s", "S", 0x53),
    ka("d", "D", 0x44),
    ka("f", "F", 0x46),
    ka("g", "G", 0x47),
    ka("h", "H", 0x48),
    ka("j", "J", 0x4A),
    ka("k", "K", 0x4B),
    ka("l", "L", 0x4C),
    ks(";", ":", 0xBA, 1.0),
    ks("'", "\"", 0xDE, 1.0),
    kw(en("Enter"), VK_ENTER, 2.0),
];

const ROW_BOT: &[KeyDef] = &[
    km(en("Shift"), VK_LSHIFT, 1.8),
    ka("z", "Z", 0x5A),
    ka("x", "X", 0x58),
    ka("c", "C", 0x43),
    ka("v", "V", 0x56),
    ka("b", "B", 0x42),
    ka("n", "N", 0x4E),
    ka("m", "M", 0x4D),
    ks(",", "<", 0xBC, 1.0),
    ks(".", ">", 0xBE, 1.0),
    ks("/", "?", 0xBF, 1.0),
    ke("↑", 0x26, 1.2),
    ke("End", 0x23, 1.4),
];

const ROW_MOD: &[KeyDef] = &[
    km(en("Ctrl"), VK_LCTRL, 1.4),
    km("Win", VK_LWIN, 1.3),
    km("Alt", VK_LALT, 1.3),
    kspace(4.8),
    ke("PgUp", 0x21, 1.2),
    ke("PgDn", 0x22, 1.2),
    ke("←", 0x25, 1.1),
    ke("↓", 0x28, 1.1),
    ke("→", 0x27, 1.1),
];

const COMPACT_NUM: &[KeyDef] = &[
    ks("1", "!", 0x31, 1.0),
    ks("2", "@", 0x32, 1.0),
    ks("3", "#", 0x33, 1.0),
    ks("4", "$", 0x34, 1.0),
    ks("5", "%", 0x35, 1.0),
    ks("6", "^", 0x36, 1.0),
    ks("7", "&", 0x37, 1.0),
    ks("8", "*", 0x38, 1.0),
    ks("9", "(", 0x39, 1.0),
    ks("0", ")", 0x30, 1.0),
    kw("⌫", VK_BACKSPACE, 1.5),
];

const COMPACT_TOP: &[KeyDef] = &[
    ka("q", "Q", 0x51),
    ka("w", "W", 0x57),
    ka("e", "E", 0x45),
    ka("r", "R", 0x52),
    ka("t", "T", 0x54),
    ka("y", "Y", 0x59),
    ka("u", "U", 0x55),
    ka("i", "I", 0x49),
    ka("o", "O", 0x4F),
    ka("p", "P", 0x50),
    ks("-", "_", 0xBD, 1.0),
];

const COMPACT_MID: &[KeyDef] = &[
    ka("a", "A", 0x41),
    ka("s", "S", 0x53),
    ka("d", "D", 0x44),
    ka("f", "F", 0x46),
    ka("g", "G", 0x47),
    ka("h", "H", 0x48),
    ka("j", "J", 0x4A),
    ka("k", "K", 0x4B),
    ka("l", "L", 0x4C),
    kw(en("Enter"), VK_ENTER, 2.0),
];

const COMPACT_BOT: &[KeyDef] = &[
    km(en("Shift"), VK_LSHIFT, 1.6),
    ka("z", "Z", 0x5A),
    ka("x", "X", 0x58),
    ka("c", "C", 0x43),
    ka("v", "V", 0x56),
    ka("b", "B", 0x42),
    ka("n", "N", 0x4E),
    ka("m", "M", 0x4D),
    ks(",", "<", 0xBC, 1.0),
    ks(".", ">", 0xBE, 1.0),
    kspace(2.2),
];

struct Palette {
    panel_fill: Color32,
    panel_rim: Color32,
    panel_rim_top: Color32,
    panel_stroke_w: f32,
    divider: Color32,
    key_alpha: Color32,
    key_special: Color32,
    key_hover: Color32,
    key_pressed: Color32,
    key_rim: Color32,
    key_top_sheen: Color32,
    key_bottom_lip: Color32,
    key_enter_fill: Color32,
    key_enter_rim: Color32,
    key_enter_text: Color32,
    key_text: Color32,
    secondary_text: Color32,
    mod_sticky_fill: Color32,
    mod_locked_fill: Color32,
    mod_rim: Color32,
    mod_text: Color32,
    mod_led: Color32,
    focus_ring: Color32,
    focus_gap: Color32,
    focus_width: f32,
    pill_fill: Color32,
    pill_hover: Color32,
    pill_rim: Color32,
    badge_fill: Color32,
}

impl Palette {
    fn of(look: Look) -> Self {
        match look {
            Look::Day => Self {
                panel_fill: Color32::from_rgba_unmultiplied(243, 244, 247, 250),
                panel_rim: ob::DAY_OUTLINE_VARIANT,
                panel_rim_top: Color32::WHITE,
                panel_stroke_w: 1.0,
                divider: ob::DAY_SEPARATOR,
                key_alpha: ob::DAY_SURFACE_LOWEST,
                key_special: ob::DAY_SURFACE,
                key_hover: ob::DAY_SURFACE_HIGHEST,
                key_pressed: ob::DAY_SURFACE_BRIGHT,
                key_rim: ob::DAY_OUTLINE_VARIANT,
                key_top_sheen: Color32::WHITE,
                key_bottom_lip: Color32::from_rgb(0xC6, 0xCC, 0xDA),
                key_enter_fill: ob::DAY_RUBY_SOFT,
                key_enter_rim: ob::DAY_RUBY_HAIRLINE,
                key_enter_text: ob::DAY_RUBY_TEXT,
                key_text: ob::DAY_ON_SURFACE,
                secondary_text: ob::DAY_ON_SURFACE_VARIANT,
                mod_sticky_fill: ob::DAY_RUBY_FILL,
                mod_locked_fill: ob::DAY_RUBY_FILL_STRONG,
                mod_rim: ob::DAY_RUBY_FILL_STRONG,
                mod_text: ob::DAY_RUBY_ON_FILL,
                mod_led: Color32::WHITE,
                focus_ring: ob::DAY_FOCUS_RING,
                focus_gap: Color32::WHITE,
                focus_width: 2.5,
                pill_fill: ob::DAY_SURFACE,
                pill_hover: ob::DAY_SURFACE_HIGHEST,
                pill_rim: ob::DAY_OUTLINE_VARIANT,
                badge_fill: ob::DAY_SURFACE_HIGH,
            },
            Look::HighContrast => Self {
                panel_fill: ob::HC_CANVAS,
                panel_rim: ob::HC_RIM,
                panel_rim_top: ob::HC_RIM,
                panel_stroke_w: 2.0,
                divider: ob::HC_RIM,
                key_alpha: ob::HC_SURFACE_HIGH,
                key_special: ob::HC_SURFACE_LOW,
                key_hover: ob::HC_SURFACE_BRIGHT,
                key_pressed: ob::HC_RUBY_FILL,
                key_rim: ob::HC_RIM,
                key_top_sheen: Color32::TRANSPARENT,
                key_bottom_lip: Color32::TRANSPARENT,
                key_enter_fill: ob::HC_RUBY_SOFT,
                key_enter_rim: ob::HC_RUBY_TEXT,
                key_enter_text: ob::HC_ON_SURFACE,
                key_text: ob::HC_ON_SURFACE,
                secondary_text: ob::HC_ON_SURFACE,
                mod_sticky_fill: ob::HC_RUBY_FILL,
                mod_locked_fill: ob::HC_RUBY_FILL,
                mod_rim: Color32::WHITE,
                mod_text: Color32::WHITE,
                mod_led: Color32::WHITE,
                focus_ring: ob::HC_FOCUS_RING_COLOR,
                focus_gap: Color32::BLACK,
                focus_width: 3.5,
                pill_fill: ob::HC_SURFACE_HIGH,
                pill_hover: ob::HC_SURFACE_BRIGHT,
                pill_rim: ob::HC_RIM,
                badge_fill: ob::HC_SURFACE_HIGH,
            },
            Look::Night | Look::Oled => Self {
                panel_fill: Color32::from_rgba_unmultiplied(15, 17, 24, 246),
                panel_rim: ob::DRAWER_PANEL_RIM,
                panel_rim_top: ob::DRAWER_PANEL_RIM_TOP,
                panel_stroke_w: 1.0,
                divider: ob::NIGHT_SEPARATOR,
                key_alpha: ob::NIGHT_SURFACE_HIGH,
                key_special: ob::NIGHT_SURFACE_LOW,
                key_hover: ob::NIGHT_SURFACE_BRIGHT,
                key_pressed: ob::RUBY_FILL_STRONG,
                key_rim: ob::NIGHT_OUTLINE_VARIANT,
                key_top_sheen: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                key_bottom_lip: Color32::from_rgba_unmultiplied(4, 5, 8, 175),
                key_enter_fill: ob::RUBY_SOFT,
                key_enter_rim: ob::RUBY_HAIRLINE,
                key_enter_text: ob::NIGHT_ON_SURFACE,
                key_text: ob::NIGHT_ON_SURFACE,
                secondary_text: ob::NIGHT_ON_SURFACE_VARIANT,
                mod_sticky_fill: ob::RUBY_FILL,
                mod_locked_fill: ob::RUBY_FILL_STRONG,
                mod_rim: ob::RUBY_TEXT,
                mod_text: ob::RUBY_ON_FILL,
                mod_led: Color32::WHITE,
                focus_ring: ob::NIGHT_FOCUS_RING,
                focus_gap: ob::NIGHT_SURFACE_LOWEST,
                focus_width: 2.5,
                pill_fill: ob::NIGHT_SURFACE_HIGH,
                pill_hover: ob::NIGHT_SURFACE_HIGHEST,
                pill_rim: ob::NIGHT_OUTLINE_VARIANT,
                badge_fill: ob::NIGHT_SURFACE_HIGHEST,
            },
        }
    }
}

/// Draws the Obsidian Ruby On-Screen PC Virtual Keyboard anchored above the bottom safe area.
/// Returns any host key events produced on this frame.
pub fn draw(ctx: &Context, state: &mut PcKeyboardState) -> Vec<PcKeyEvent> {
    let mut events = Vec::new();
    if !state.visible {
        state.last_rect = None;
        return events;
    }
    state.follow_fingers(ctx, &mut events);
    if !state.visible {
        return events;
    }
    state.clamp_focus();
    let pal = Palette::of(crate::theme::look());
    let safe = super::safe_area::safe_area(ctx);
    let screen = ctx.content_rect();
    let max_w = (screen.width() - safe.left - safe.right - 24.0).clamp(320.0, 960.0);
    let gap = if screen.width() < 480.0 { 3.5 } else { 5.0 };
    let rows = state.rows();
    let row_h = state.layout.row_height(screen.height(), gap, rows.len());
    let shift_active = state.shift.is_active();
    // The switches have the controller's selection while they are open.
    let show_pad_focus = state.pad_style.is_some() && state.choosing.is_none();

    let area_resp = egui::Area::new(Id::unique("nightjar-pc-keyboard"))
        .order(Order::Foreground)
        .interactable(true)
        .fade_in(false)
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -(safe.bottom + BELOW)))
        .show(ctx, |ui| {
            ui.set_max_width(max_w);
            let bg_idx = ui.painter().add(egui::Shape::Noop);
            let frame = egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(12, MARGIN_Y))
                .show(ui, |ui| {
                    draw_header(ui, state, &pal, max_w - 24.0, &mut events);
                    ui.add_space(6.0);
                    if state.choosing.is_some() {
                        draw_group_switches(ui, state, &pal, max_w - 24.0, &mut events);
                        ui.add_space(6.0);
                    }
                    let avail_w = (max_w - 24.0).max(280.0);
                    let mut focused_rect: Option<Rect> = None;
                    let row_h = state.key_height(row_h, screen.height());
                    let now = ui.input(|i| i.time);
                    let spacing = ui.spacing().item_spacing.y;
                    let hints = state.pad_style.map(|style| {
                        let short = screen.height() < 480.0;
                        Hints::new(ui, style, state.swap_face_buttons, &pal, avail_w, short)
                    });
                    let taken = safe.top
                        + safe.bottom
                        + BELOW
                        + ABOVE
                        + 2.0 * f32::from(MARGIN_Y)
                        + (ui.cursor().top() - ui.min_rect().top())
                        + hints.as_ref().map_or(0.0, Hints::height);
                    let fit = RowFit {
                        key: row_h,
                        line: ui.spacing().interact_size.y,
                        between: spacing + gap,
                    }
                    .into_room(rows.len(), screen.height() - taken);
                    let row_h = fit.key;
                    ui.spacing_mut().interact_size.y = fit.line;
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (r_idx, row) in rows.iter().enumerate() {
                        let total_w: f32 = row.iter().map(|k| k.weight).sum();
                        let gaps = gap * (row.len().saturating_sub(1) as f32);
                        let unit = ((avail_w - gaps) / total_w).max(16.0);
                        ui.horizontal(|ui| {
                            fill_line(ui);
                            ui.spacing_mut().item_spacing = Vec2::splat(gap);
                            let mut used = 0.0_f32;
                            for (c_idx, key) in row.iter().enumerate() {
                                let w = if c_idx + 1 == row.len() {
                                    // Absorb sub-pixel flooring on the trailing key so rows align flush.
                                    (avail_w - used).max((unit * key.weight).floor())
                                } else {
                                    let kw = (unit * key.weight).floor();
                                    used += kw + gap;
                                    kw
                                };
                                let (rect, resp) =
                                    ui.allocate_exact_size(vec2(w, row_h), Sense::click());
                                let mod_state = if key.is_mod {
                                    state.modifier_state(key.vk)
                                } else {
                                    ModifierState::Off
                                };
                                let is_focused = show_pad_focus
                                    && state.focus_row == r_idx
                                    && state.focus_col == c_idx;
                                if is_focused {
                                    focused_rect = Some(rect);
                                }
                                // Half the gap belongs to each neighbour, so no finger falls between.
                                let touched = rect.expand(gap * 0.5);
                                let held = state.press_by_finger(touched, key, now, &mut events);
                                draw_keycap(
                                    ui,
                                    rect,
                                    &resp,
                                    held,
                                    key,
                                    shift_active,
                                    mod_state,
                                    row_h,
                                    &pal,
                                );
                                if resp.clicked() && !state.pointer_is_finger() {
                                    state.focus_row = r_idx;
                                    state.focus_col = c_idx;
                                    if key.is_mod {
                                        state.toggle_modifier(key.vk, &mut events);
                                    } else {
                                        state.tap_key(key.vk, key.extended, &mut events);
                                    }
                                }
                            }
                        });
                        if r_idx + 1 < rows.len() {
                            ui.add_space(fit.between);
                        }
                    }
                    // Paint gamepad focus ring above all keycaps so adjacent keys never clip it.
                    if let Some(rect) = focused_rect {
                        let cr = CornerRadius::same(8);
                        ui.painter().rect_stroke(
                            rect.expand(0.5),
                            cr,
                            Stroke::new(2.0, pal.focus_gap),
                            StrokeKind::Outside,
                        );
                        ui.painter().rect_stroke(
                            rect.expand(2.0),
                            CornerRadius::same(9),
                            Stroke::new(pal.focus_width, pal.focus_ring),
                            StrokeKind::Outside,
                        );
                    }
                    if let Some(hints) = hints {
                        hints.draw(ui, &pal);
                    }
                });
            let panel = frame.response.rect;
            let cr = CornerRadius::same(14);
            let rect_shape = egui::Shape::Rect(egui::epaint::RectShape::new(
                panel,
                cr,
                pal.panel_fill,
                Stroke::new(pal.panel_stroke_w, pal.panel_rim),
                StrokeKind::Inside,
            ));
            let bg = if pal.panel_stroke_w <= 1.0 {
                let top_inset = 12.0;
                egui::Shape::Vec(vec![
                    rect_shape,
                    egui::Shape::line_segment(
                        [
                            pos2(panel.left() + top_inset, panel.top() + 0.5),
                            pos2(panel.right() - top_inset, panel.top() + 0.5),
                        ],
                        Stroke::new(1.0, pal.panel_rim_top),
                    ),
                ])
            } else {
                rect_shape
            };
            ui.painter().set(bg_idx, bg);
        });
    state.last_rect = state.visible.then_some(area_resp.response.rect);
    events
}

/// Gives a row its height in egui's first pass too. That one measures a new area unseen and makes
/// rows as low as what is in them, so the keyboard first showed too far down.
fn fill_line(ui: &mut Ui) {
    ui.set_min_height(ui.spacing().interact_size.y);
}

fn draw_header(
    ui: &mut Ui,
    state: &mut PcKeyboardState,
    pal: &Palette,
    width: f32,
    events: &mut Vec<PcKeyEvent>,
) {
    ui.horizontal(|ui| {
        fill_line(ui);
        ui.spacing_mut().item_spacing.x = 8.0;
        // On a narrow phone the held modifiers need the title's room beside the buttons.
        if width >= 480.0 || state.modifiers() == 0 {
            ui.label(
                egui::RichText::new(tr("PC keyboard"))
                    .font(semibold(text::LABEL))
                    .color(pal.key_text),
            );
        }
        // Active sticky / locked modifier pills for 3 m visibility.
        for (vk, name) in [
            (VK_LCTRL, tr("Ctrl")),
            (VK_LALT, "Alt"),
            (VK_LSHIFT, tr("Shift")),
            (VK_LWIN, "Win"),
        ] {
            let st = state.modifier_state(vk);
            if st.is_active() {
                let badge = if st.is_locked() {
                    format!("{name} · {}", tr("Lock"))
                } else {
                    name.to_owned()
                };
                draw_mod_pill(ui, &badge, st.is_locked(), pal);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            // Clean Close [×] button with accessible label.
            let close_label = tr("Close");
            let (close_rect, close_resp) = ui.allocate_exact_size(vec2(32.0, 26.0), Sense::click());
            close_resp
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, close_label));
            let close_fill = if close_resp.is_pointer_button_down_on() {
                pal.key_pressed
            } else if close_resp.hovered() {
                pal.pill_hover
            } else {
                pal.pill_fill
            };
            let cr = CornerRadius::same(7);
            ui.painter().rect(
                close_rect,
                cr,
                close_fill,
                Stroke::new(1.0, pal.pill_rim),
                StrokeKind::Inside,
            );
            let c = close_rect.center();
            let d = 4.5;
            let cross_color = if close_resp.is_pointer_button_down_on() {
                pal.mod_text
            } else {
                pal.key_text
            };
            let stroke = Stroke::new(1.75, cross_color);
            ui.painter()
                .line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], stroke);
            ui.painter()
                .line_segment([pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d)], stroke);
            if close_resp.clicked() {
                state.close(events);
                state.closed_by_user = true;
            }
            // Layout toggle pill (Standard / Compact).
            if header_pill(ui, state.layout.label(), 66.0, None, pal).clicked() {
                state.toggle_layout();
            }
            // Opens the switches for the groups of keys in a row of their own.
            if header_pill(ui, tr("Keys"), 44.0, Some(state.choosing.is_some()), pal).clicked() {
                state.toggle_choosing();
            }
        });
    });
}

/// A text button in the header, filled while what it opens (`open`, for one that opens something) is
/// open.
fn header_pill(
    ui: &mut Ui,
    label: &str,
    min_width: f32,
    open: Option<bool>,
    pal: &Palette,
) -> egui::Response {
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), semibold(text::CAPTION), pal.key_text);
    let width = (galley.size().x + 18.0).max(min_width);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    resp.widget_info(|| match open {
        Some(open) => egui::WidgetInfo::selected(egui::Role::Button, true, open, label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, true, label),
    });
    let open = open == Some(true);
    let pressed = resp.is_pointer_button_down_on();
    let fill = if pressed {
        pal.key_pressed
    } else if open {
        pal.mod_sticky_fill
    } else if resp.hovered() {
        pal.pill_hover
    } else {
        pal.pill_fill
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(7),
        fill,
        Stroke::new(1.0, pal.pill_rim),
        StrokeKind::Inside,
    );
    let ink = if pressed || open {
        pal.mod_text
    } else {
        pal.key_text
    };
    ui.painter()
        .galley_with_override_text_color(rect.center() - galley.size() * 0.5, galley, ink);
    resp
}

/// The switches for the groups of keys, sharing the keyboard's width: filled while the group shows,
/// struck through while it is hidden.
fn draw_group_switches(
    ui: &mut Ui,
    state: &mut PcKeyboardState,
    pal: &Palette,
    width: f32,
    events: &mut Vec<PcKeyEvent>,
) {
    const GAP: f32 = 6.0;
    let count = state.offered_groups().count().max(1) as f32;
    let each = ((width - GAP * (count - 1.0)) / count).floor();
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        for group in state.offered_groups() {
            let on = state.shown.shows(group);
            let (rect, resp) = ui.allocate_exact_size(vec2(each, 44.0), Sense::click());
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, group.name())
            });
            let (fill, ink) = if on || resp.is_pointer_button_down_on() {
                (pal.mod_sticky_fill, pal.mod_text)
            } else if resp.hovered() {
                (pal.pill_hover, pal.secondary_text)
            } else {
                (pal.pill_fill, pal.secondary_text)
            };
            let cr = CornerRadius::same(8);
            ui.painter().rect(
                rect,
                cr,
                fill,
                Stroke::new(1.0, pal.pill_rim),
                StrokeKind::Inside,
            );
            let legend = ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                group.legend(),
                semibold(text::LABEL),
                ink,
            );
            if !on {
                ui.painter().line_segment(
                    [legend.left_center(), legend.right_center()],
                    Stroke::new(1.5, ink),
                );
            }
            if state.pad_style.is_some() && state.choosing == Some(group) {
                ui.painter().rect_stroke(
                    rect,
                    cr,
                    Stroke::new(pal.focus_width, pal.focus_ring),
                    StrokeKind::Inside,
                );
            }
            if resp.clicked() {
                clicked = Some(group);
            }
        }
    });
    if let Some(group) = clicked {
        state.choosing = Some(group);
        state.toggle_group(group, events);
    }
}

fn draw_mod_pill(ui: &mut Ui, label: &str, locked: bool, pal: &Palette) {
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), semibold(text::CAPTION), pal.mod_text);
    let size = vec2(galley.size().x + 14.0, 20.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let fill = if locked {
        pal.mod_locked_fill
    } else {
        pal.mod_sticky_fill
    };
    let cr = CornerRadius::same(6);
    let stroke = if locked {
        Stroke::new(1.0, pal.mod_rim)
    } else {
        Stroke::NONE
    };
    ui.painter()
        .rect(rect, cr, fill, stroke, StrokeKind::Inside);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, pal.mod_text);
}

#[allow(clippy::too_many_arguments)]
fn draw_keycap(
    ui: &Ui,
    rect: Rect,
    resp: &egui::Response,
    held: bool,
    key: &KeyDef,
    shift_active: bool,
    mod_state: ModifierState,
    row_h: f32,
    pal: &Palette,
) {
    let pressed = held || resp.is_pointer_button_down_on();
    let is_enter = key.vk == VK_ENTER;
    let (fill, rim, rim_w, ink) = match mod_state {
        ModifierState::Locked => (pal.mod_locked_fill, pal.mod_rim, 1.5, pal.mod_text),
        ModifierState::Sticky => (pal.mod_sticky_fill, pal.mod_rim, 1.25, pal.mod_text),
        ModifierState::Off if pressed => (pal.key_pressed, pal.mod_rim, 1.0, pal.mod_text),
        ModifierState::Off if is_enter && resp.hovered() => {
            (pal.mod_sticky_fill, pal.mod_rim, 1.25, pal.mod_text)
        }
        ModifierState::Off if is_enter => (
            pal.key_enter_fill,
            pal.key_enter_rim,
            if pal.panel_stroke_w > 1.0 { 1.5 } else { 1.0 },
            pal.key_enter_text,
        ),
        ModifierState::Off if resp.hovered() => (pal.key_hover, pal.key_rim, 1.0, pal.key_text),
        ModifierState::Off if key.special => (pal.key_special, pal.key_rim, 1.0, pal.key_text),
        ModifierState::Off => (pal.key_alpha, pal.key_rim, 1.0, pal.key_text),
    };
    let cr = CornerRadius::same(7);
    let painter = ui.painter();
    painter.rect(rect, cr, fill, Stroke::new(rim_w, rim), StrokeKind::Inside);
    // Tactile sculpted hardware keycap bevel: subtle bottom lip + top specular catchlight
    // when unpressed (zero blur, omitted in High-Contrast).
    if !pressed && pal.key_bottom_lip.a() > 0 {
        let inset = 6.0;
        let lip_y = rect.bottom() - 1.75;
        let lip = if mod_state.is_active() {
            Color32::from_black_alpha(64)
        } else if is_enter {
            pal.key_enter_rim
        } else {
            pal.key_bottom_lip
        };
        painter.line_segment(
            [
                pos2(rect.left() + inset, lip_y),
                pos2(rect.right() - inset, lip_y),
            ],
            Stroke::new(1.5, lip),
        );
    }
    if !pressed && pal.key_top_sheen.a() > 0 && !mod_state.is_active() {
        let inset = 7.0;
        let sheen_y = rect.top() + 1.25;
        painter.line_segment(
            [
                pos2(rect.left() + inset, sheen_y),
                pos2(rect.right() - inset, sheen_y),
            ],
            Stroke::new(1.0, pal.key_top_sheen),
        );
    }

    let press_dy = if pressed { 1.0 } else { 0.0 };

    // Hardware-style LED indicator on active modifiers: dot for Sticky, bar for Locked.
    if mod_state.is_active() {
        let led_w = if mod_state.is_locked() {
            (rect.width() * 0.38).clamp(14.0, 26.0)
        } else {
            6.0
        };
        let led_h = 2.5;
        let led = Rect::from_center_size(
            pos2(rect.center().x, rect.top() + 5.5 + press_dy),
            vec2(led_w, led_h),
        );
        painter.rect_filled(led, CornerRadius::same(2), pal.mod_led);
    }

    let primary = match key.shifted {
        Some(upper) if shift_active => upper,
        _ => tr(key.label),
    };
    if key.vk == VK_BACKSPACE {
        draw_backspace_icon(
            ui,
            rect.center() + vec2(0.0, press_dy),
            (row_h * 0.42).clamp(14.0, 20.0),
            ink,
        );
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Backspace"));
        return;
    }
    let chars = if primary.is_ascii() {
        primary.len()
    } else {
        primary.chars().count()
    };
    let font_sz = if chars > 3 {
        (row_h * 0.28).clamp(10.0, 12.5)
    } else if chars > 1 {
        (row_h * 0.31).clamp(11.0, 13.5)
    } else {
        (row_h * 0.36).clamp(12.5, 16.0)
    };
    let text_center = if mod_state.is_active() {
        pos2(rect.center().x, rect.center().y + 2.5 + press_dy)
    } else {
        pos2(rect.center().x, rect.center().y - 0.5 + press_dy)
    };
    painter.text(
        text_center,
        Align2::CENTER_CENTER,
        primary,
        semibold(font_sz),
        ink,
    );

    // Subtle secondary shifted legend in top-right corner for punctuation/number keys.
    if let Some(upper) = key.shifted
        && !shift_active
        && !key.label.bytes().all(|b| b.is_ascii_alphabetic())
        && row_h >= 34.0
        && rect.width() >= 30.0
    {
        painter.text(
            pos2(rect.right() - 5.0, rect.top() + 4.0),
            Align2::RIGHT_TOP,
            upper,
            regular(9.5),
            pal.secondary_text,
        );
    }

    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, primary));
}

/// What the controller's buttons do, below the keys. Measured before the keys are laid out, which
/// get lower where the hints leave them little room.
struct Hints {
    items: Vec<Hint>,
    /// How many of them each line has.
    lines: Vec<usize>,
    /// A line's height, and the space above the divider.
    line: f32,
    above: f32,
}

impl Hints {
    /// egui does not wrap a row of rows, and one line of all the hints is wider than a phone or a
    /// narrow window, so they are measured and split to fit `width`.
    fn new(ui: &Ui, style: Style, swap_face: bool, pal: &Palette, width: f32, short: bool) -> Self {
        let confirm = style.face(if swap_face { Face::East } else { Face::South });
        let cancel = style.face(if swap_face { Face::South } else { Face::East });
        let items: Vec<Hint> = [
            (confirm, Some(tr("OK"))),
            (cancel, Some(tr("Close"))),
            (style.face(Face::West), None),
            (style.face(Face::North), Some(tr("Space"))),
            (style.left_shoulder(), Some(tr("Shift"))),
            (style.right_shoulder(), Some(tr("Layout"))),
            (style.start(), Some(tr("Enter"))),
            (style.select(), Some(tr("Keys"))),
        ]
        .into_iter()
        .map(|(button, desc)| Hint::new(ui, button, desc, pal))
        .collect();
        let widths: Vec<f32> = items.iter().map(Hint::width).collect();
        let lines = hint_lines(&widths, width);
        let spacing = ui.spacing();
        let lowest = items.iter().map(Hint::height).fold(HINT_HEIGHT, f32::max);
        Self {
            line: if short || lines.len() > 1 {
                lowest
            } else {
                lowest.max(spacing.interact_size.y)
            },
            above: 7.0 + if short { 0.0 } else { spacing.item_spacing.y },
            items,
            lines,
        }
    }

    fn height(&self) -> f32 {
        let lines = self.lines.len() as f32;
        self.above + HINT_BELOW_DIVIDER + lines * self.line + (lines - 1.0) * HINT_LINE_GAP
    }

    fn draw(self, ui: &mut Ui, pal: &Palette) {
        ui.add_space(self.above);
        let full = ui.available_rect_before_wrap();
        ui.painter().line_segment(
            [full.left_top(), full.right_top()],
            Stroke::new(1.0, pal.divider),
        );
        ui.add_space(HINT_BELOW_DIVIDER);
        ui.spacing_mut().interact_size.y = self.line;
        let mut items = self.items.into_iter();
        for (index, count) in self.lines.into_iter().enumerate() {
            if index > 0 {
                ui.add_space(HINT_LINE_GAP);
            }
            ui.horizontal(|ui| {
                fill_line(ui);
                ui.spacing_mut().item_spacing.x = HINT_GAP;
                for hint in items.by_ref().take(count) {
                    ui.horizontal(|ui| hint.draw(ui, pal));
                }
            });
        }
    }
}

const HINT_BELOW_DIVIDER: f32 = 5.0;
const HINT_LINE_GAP: f32 = 4.0;
const HINT_HEIGHT: f32 = 19.0;
/// The space between two hints, and between a button and what it does.
const HINT_GAP: f32 = 12.0;
const HINT_INNER_GAP: f32 = 4.0;
const BACKSPACE_ICON_WIDTH: f32 = 18.0;

/// A controller button and what it does; without a text it is the backspace icon.
struct Hint {
    badge: f32,
    button: std::sync::Arc<egui::Galley>,
    desc: Option<std::sync::Arc<egui::Galley>>,
}

impl Hint {
    fn new(ui: &Ui, button: &str, desc: Option<&str>, pal: &Palette) -> Self {
        let line =
            |text: &str, font, color| ui.painter().layout_no_wrap(text.to_owned(), font, color);
        let button = line(button, semibold(text::CAPTION), pal.key_text);
        Self {
            badge: (button.size().x + 10.0).max(20.0),
            button,
            desc: desc.map(|desc| line(desc, regular(text::CAPTION), pal.secondary_text)),
        }
    }

    fn height(&self) -> f32 {
        self.desc.as_ref().map_or(0.0, |text| text.size().y)
    }

    fn width(&self) -> f32 {
        let desc = self
            .desc
            .as_ref()
            .map_or(BACKSPACE_ICON_WIDTH, |text| text.size().x);
        self.badge + HINT_INNER_GAP + desc
    }

    fn draw(self, ui: &mut Ui, pal: &Palette) {
        ui.spacing_mut().item_spacing.x = HINT_INNER_GAP;
        let (badge, _) = ui.allocate_exact_size(vec2(self.badge, HINT_HEIGHT), Sense::hover());
        ui.painter().rect(
            badge,
            CornerRadius::same(5),
            pal.badge_fill,
            Stroke::new(1.0, pal.key_rim),
            StrokeKind::Inside,
        );
        ui.painter().galley(
            badge.center() - self.button.size() * 0.5,
            self.button,
            pal.key_text,
        );
        if let Some(text) = self.desc {
            ui.label(text);
        } else {
            let (icon, _) =
                ui.allocate_exact_size(vec2(BACKSPACE_ICON_WIDTH, HINT_HEIGHT), Sense::hover());
            draw_backspace_icon(ui, icon.center(), 13.0, pal.secondary_text);
        }
    }
}

/// How many hints of these `widths` go on each line of `room`.
fn hint_lines(widths: &[f32], room: f32) -> Vec<usize> {
    let mut lines: Vec<usize> = Vec::new();
    let mut used = f32::INFINITY;
    for width in widths {
        // egui rounds what it lays out to whole pixels.
        let width = width.ceil() + 1.0;
        if used + HINT_GAP + width > room {
            lines.push(0);
            used = width;
        } else {
            used += HINT_GAP + width;
        }
        *lines.last_mut().expect("the first hint starts a line") += 1;
    }
    lines
}

/// Crisp vector backspace glyph (`⌫`) independent of bundled font coverage.
fn draw_backspace_icon(ui: &Ui, center: Pos2, size: f32, color: Color32) {
    let hw = size * 0.62;
    let hh = size * 0.42;
    let tip_x = center.x - hw;
    let body_l = center.x - hw * 0.35;
    let right = center.x + hw;
    let top = center.y - hh;
    let bot = center.y + hh;
    let stroke = Stroke::new((size * 0.11).clamp(1.25, 1.85), color);
    let pts = [
        pos2(tip_x, center.y),
        pos2(body_l, top),
        pos2(right, top),
        pos2(right, bot),
        pos2(body_l, bot),
    ];
    ui.painter()
        .add(egui::Shape::closed_line(pts.to_vec(), stroke));
    let cx = (body_l + right) * 0.5;
    let d = hh * 0.46;
    ui.painter().line_segment(
        [pos2(cx - d, center.y - d), pos2(cx + d, center.y + d)],
        stroke,
    );
    ui.painter().line_segment(
        [pos2(cx + d, center.y - d), pos2(cx - d, center.y + d)],
        stroke,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticky_modifier_combines_and_releases_after_key_tap() {
        let mut st = PcKeyboardState {
            visible: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        st.toggle_modifier(VK_LCTRL, &mut out); // Off -> Sticky (Ctrl down)
        assert_eq!(st.ctrl, ModifierState::Sticky);
        assert_eq!(out.len(), 1);
        assert_eq!(
            (out[0].vk, out[0].down, out[0].modifiers),
            (VK_LCTRL, true, MOD_CTRL)
        );

        out.clear();
        st.tap_key(0x43, false, &mut out); // C
        assert_eq!(
            st.ctrl,
            ModifierState::Off,
            "sticky Ctrl releases after chord tap"
        );
        assert_eq!(out.len(), 3);
        assert_eq!(
            (out[0].vk, out[0].down, out[0].modifiers),
            (0x43, true, MOD_CTRL)
        );
        assert_eq!(
            (out[1].vk, out[1].down, out[1].modifiers),
            (0x43, false, MOD_CTRL)
        );
        assert_eq!(
            (out[2].vk, out[2].down, out[2].modifiers),
            (VK_LCTRL, false, 0)
        );
    }

    #[test]
    fn double_tap_modifier_locks_across_taps_and_releases_on_close() {
        let mut st = PcKeyboardState {
            visible: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        // Tap 1: Off -> Sticky (emits key down).
        st.toggle_modifier(VK_LSHIFT, &mut out);
        assert_eq!(st.shift, ModifierState::Sticky);
        assert_eq!(out.len(), 1);
        assert!(out[0].down);

        // Tap 2: Sticky -> Locked (stays down on host, no duplicate key-down).
        out.clear();
        st.toggle_modifier(VK_LSHIFT, &mut out);
        assert_eq!(st.shift, ModifierState::Locked);
        assert!(out.is_empty());

        // Key tap preserves Locked Shift while releasing Sticky Ctrl.
        st.toggle_modifier(VK_LCTRL, &mut out);
        out.clear();
        st.tap_key(0x41, false, &mut out); // A
        assert_eq!(st.shift, ModifierState::Locked, "locked Shift stays active");
        assert_eq!(st.ctrl, ModifierState::Off, "sticky Ctrl released");
        assert_eq!(out[0].modifiers, MOD_SHIFT | MOD_CTRL);
        assert_eq!(
            out[2],
            PcKeyEvent {
                vk: VK_LCTRL,
                down: false,
                modifiers: MOD_SHIFT,
                flags: 0
            }
        );

        // Close unconditionally releases Locked Shift too.
        out.clear();
        st.close(&mut out);
        assert!(!st.visible);
        assert_eq!(st.shift, ModifierState::Off);
        assert_eq!(
            out,
            vec![PcKeyEvent {
                vk: VK_LSHIFT,
                down: false,
                modifiers: 0,
                flags: 0
            }]
        );
    }

    #[test]
    fn third_tap_unlocks_locked_modifier() {
        let mut st = PcKeyboardState {
            visible: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        st.toggle_modifier(VK_LSHIFT, &mut out); // Sticky
        st.toggle_modifier(VK_LSHIFT, &mut out); // Locked
        out.clear();
        st.toggle_modifier(VK_LSHIFT, &mut out); // Off
        assert_eq!(st.shift, ModifierState::Off);
        assert_eq!(
            out,
            vec![PcKeyEvent {
                vk: VK_LSHIFT,
                down: false,
                modifiers: 0,
                flags: 0
            }]
        );
    }

    #[test]
    fn gamepad_navigation_wraps_cleanly_and_tracks_horizontal_position() {
        let mut st = PcKeyboardState {
            visible: true,
            focus_row: 0,
            focus_col: 0,
            ..Default::default()
        };
        let mut out = Vec::new();
        assert_eq!(st.focused_key_vk(), 0x1B); // Esc

        // Left wraps to trailing key in row 0 (Del).
        assert!(!st.handle_gamepad_action(PcGamepadAction::Left, &mut out));
        assert_eq!(st.focus_row, 0);
        assert_eq!(st.focused_key_vk(), 0x2E); // Del

        // Right wraps back to Esc.
        st.handle_gamepad_action(PcGamepadAction::Right, &mut out);
        assert_eq!((st.focus_row, st.focus_col), (0, 0));

        // Up from row 0 wraps to bottom row (row 5: Ctrl).
        st.handle_gamepad_action(PcGamepadAction::Up, &mut out);
        assert_eq!(st.focus_row, st.rows().len() - 1);
        assert_eq!(st.focused_key_vk(), VK_LCTRL);

        // Move to Space (col 3 on row 5) and press Up: lands near middle of row 4 (V/B/N).
        st.focus_col = 3;
        assert_eq!(st.focused_key_vk(), VK_SPACE);
        st.handle_gamepad_action(PcGamepadAction::Up, &mut out);
        assert_eq!(st.focus_row, 4);
        assert!(
            matches!(st.focused_key_vk(), 0x43 | 0x56 | 0x42 | 0x4E),
            "Up from Space should land near center of bottom alpha row, got {:#x}",
            st.focused_key_vk()
        );

        // Down from bottom row wraps back to row 0.
        st.focus_row = st.rows().len() - 1;
        st.handle_gamepad_action(PcGamepadAction::Down, &mut out);
        assert_eq!(st.focus_row, 0);
    }

    #[test]
    fn gamepad_actions_press_backspace_space_shift_layout_enter_and_close() {
        let mut st = PcKeyboardState {
            visible: true,
            focus_row: 2,
            focus_col: 1, // 'Q'
            ..Default::default()
        };
        let mut out = Vec::new();

        // LB toggles Shift Sticky.
        assert!(!st.handle_gamepad_action(PcGamepadAction::ToggleShift, &mut out));
        assert_eq!(st.shift, ModifierState::Sticky);

        // A presses focused 'Q' with Shift, then releases Sticky Shift.
        out.clear();
        assert!(!st.handle_gamepad_action(PcGamepadAction::PressFocused, &mut out));
        assert_eq!(st.shift, ModifierState::Off);
        assert_eq!(
            (out[0].vk, out[0].down, out[0].modifiers),
            (0x51, true, MOD_SHIFT)
        );
        assert_eq!(
            (out[1].vk, out[1].down, out[1].modifiers),
            (0x51, false, MOD_SHIFT)
        );
        assert_eq!((out[2].vk, out[2].down), (VK_LSHIFT, false));

        // X sends Backspace.
        out.clear();
        st.handle_gamepad_action(PcGamepadAction::Backspace, &mut out);
        assert_eq!(
            out,
            vec![
                PcKeyEvent {
                    vk: VK_BACKSPACE,
                    down: true,
                    modifiers: 0,
                    flags: 0
                },
                PcKeyEvent {
                    vk: VK_BACKSPACE,
                    down: false,
                    modifiers: 0,
                    flags: 0
                },
            ]
        );

        // Y sends Space.
        out.clear();
        st.handle_gamepad_action(PcGamepadAction::Space, &mut out);
        assert_eq!(
            (out[0].vk, out[0].down, out[1].vk, out[1].down),
            (VK_SPACE, true, VK_SPACE, false)
        );

        // Start sends Enter.
        out.clear();
        st.handle_gamepad_action(PcGamepadAction::Enter, &mut out);
        assert_eq!(
            (out[0].vk, out[0].down, out[1].vk, out[1].down),
            (VK_ENTER, true, VK_ENTER, false)
        );

        // RB switches layout Full -> Compact -> Full, keeping focus valid.
        st.handle_gamepad_action(PcGamepadAction::SwitchLayout, &mut out);
        assert_eq!(st.layout, PcKeyboardLayout::Compact);
        assert!(st.focus_row < st.rows().len());
        assert!(st.focus_col < st.rows()[st.focus_row].len());
        st.handle_gamepad_action(PcGamepadAction::SwitchLayout, &mut out);
        assert_eq!(st.layout, PcKeyboardLayout::Full);

        // B closes keyboard and releases even a locked modifier.
        st.toggle_modifier(VK_LSHIFT, &mut out);
        st.toggle_modifier(VK_LSHIFT, &mut out);
        assert_eq!(st.shift, ModifierState::Locked);
        out.clear();
        assert!(st.handle_gamepad_action(PcGamepadAction::Close, &mut out));
        assert!(!st.visible);
        assert_eq!(st.shift, ModifierState::Off);
        assert_eq!(
            out,
            vec![PcKeyEvent {
                vk: VK_LSHIFT,
                down: false,
                modifiers: 0,
                flags: 0
            }]
        );
    }

    const LAYOUTS: [PcKeyboardLayout; 2] = [PcKeyboardLayout::Full, PcKeyboardLayout::Compact];

    fn every_choice() -> impl Iterator<Item = KeyGroups> {
        (0..8u8).map(|bits| KeyGroups {
            function: bits & 1 != 0,
            numbers: bits & 2 != 0,
            navigation: bits & 4 != 0,
        })
    }

    fn vks(row: &[KeyDef]) -> Vec<u16> {
        row.iter().map(|key| key.vk).collect()
    }

    /// Android's `PcKeyGroupsTest` checks the same rule.
    #[test]
    fn hidden_groups_leave_every_other_key_once_and_esc_and_backspace_in_their_places() {
        const ESC: u16 = 0x1B;
        let all = PcKeyboardLayout::Full.rows(KeyGroups::default());
        assert_eq!(all.len(), 6);
        for (row, table) in all
            .iter()
            .zip([ROW_FN, ROW_NUM, ROW_TOP, ROW_MID, ROW_BOT, ROW_MOD])
        {
            assert_eq!(vks(row), vks(table), "nothing hidden: as it always was");
        }
        for shown in every_choice() {
            let rows = PcKeyboardLayout::Full.rows(shown);
            let keys: Vec<KeyDef> = rows.iter().flatten().copied().collect();
            let mut seen = std::collections::HashSet::new();
            assert!(
                keys.iter().all(|key| seen.insert(key.vk)),
                "{shown:?}: no key twice"
            );
            for key in all.iter().flatten() {
                let hidden = match key.vk {
                    ESC | VK_BACKSPACE => false,
                    0x70..=0x7B => !shown.function,
                    0x30..=0x39 | 0xC0 | 0xBD | 0xBB => !shown.numbers,
                    _ => key.extended && !shown.navigation,
                };
                assert_eq!(seen.contains(&key.vk), !hidden, "{shown:?}: {}", key.label);
            }
            let of = |vk: u16| {
                rows.iter()
                    .position(|row| row.iter().any(|key| key.vk == vk))
                    .unwrap()
            };
            let last = rows.len() - 1;
            let esc = of(ESC);
            assert_eq!(rows[esc][0].vk, ESC, "{shown:?}: the left end");
            assert_eq!(
                esc,
                if shown.function || shown.numbers {
                    0
                } else {
                    last
                }
            );
            let backspace = of(VK_BACKSPACE);
            assert_eq!(rows[backspace].last().unwrap().vk, VK_BACKSPACE);
            assert_eq!(
                backspace,
                if shown.numbers {
                    usize::from(shown.function)
                } else {
                    last - 1
                },
                "{shown:?}"
            );
        }
        for shown in every_choice() {
            let rows = PcKeyboardLayout::Compact.rows(shown);
            assert_eq!(rows.len(), if shown.numbers { 4 } else { 3 });
            assert_eq!(
                rows.iter()
                    .flatten()
                    .filter(|key| key.vk == VK_BACKSPACE)
                    .count(),
                1
            );
        }
    }

    #[test]
    fn fewer_rows_make_taller_keys_and_never_a_taller_keyboard() {
        let height = |rows: usize, row: f32, gap: f32| rows as f32 * row + (rows - 1) as f32 * gap;
        for layout in LAYOUTS {
            // A phone on its side, one held upright, a tablet and a monitor.
            for (screen, gap) in [(390.0, 5.0), (844.0, 3.5), (1024.0, 5.0), (1440.0, 5.0)] {
                let full_rows = layout.full_row_count();
                let full = layout.row_height(screen, gap, full_rows);
                for rows in 3..full_rows {
                    let row = layout.row_height(screen, gap, rows);
                    assert!(
                        row >= full && row <= MAX_ROW_HEIGHT,
                        "{layout:?} {screen} {rows}"
                    );
                    assert!(
                        height(rows, row, gap) <= height(full_rows, full, gap) + 0.01,
                        "{layout:?} {screen} {rows}"
                    );
                }
            }
        }
        assert!(PcKeyboardLayout::Full.row_height(390.0, 5.0, 4) >= 48.0);
    }

    #[test]
    fn a_controller_reaches_every_key_with_any_groups_hidden() {
        for layout in LAYOUTS {
            for shown in every_choice() {
                let mut st = PcKeyboardState::default();
                st.open(false);
                st.set_layout(layout);
                let mut out = Vec::new();
                st.set_shown(shown, &mut out);
                let total: usize = st.rows().iter().map(Vec::len).sum();
                let start = (st.focus_row, st.focus_col);
                let mut seen = std::collections::HashSet::from([start]);
                let mut queue = vec![start];
                while let Some(at) = queue.pop() {
                    for step in [
                        PcGamepadAction::Up,
                        PcGamepadAction::Down,
                        PcGamepadAction::Left,
                        PcGamepadAction::Right,
                    ] {
                        (st.focus_row, st.focus_col) = at;
                        st.handle_gamepad_action(step, &mut out);
                        let next = (st.focus_row, st.focus_col);
                        assert!(next.1 < st.rows()[next.0].len());
                        if seen.insert(next) {
                            queue.push(next);
                        }
                    }
                }
                assert_eq!(seen.len(), total, "{layout:?} {shown:?}");
                assert!(out.is_empty(), "moving presses nothing");
            }
        }
    }

    #[test]
    fn the_selection_keeps_its_key_or_goes_to_a_near_one() {
        let mut out = Vec::new();
        for (row, col, group, expected) in [
            (3, 5, KeyGroup::Function, vec![0x47]),         // G stays G.
            (0, 0, KeyGroup::Function, vec![0x1B]),         // Esc moves with the selection.
            (1, 13, KeyGroup::Numbers, vec![VK_BACKSPACE]), // So does Backspace.
            (0, 5, KeyGroup::Function, vec![0x34, 0x35, 0x36]), // F5: the number below it.
            (1, 5, KeyGroup::Numbers, vec![0x73, 0x74, 0x75]), // 5: the F key above it.
            (5, 8, KeyGroup::Navigation, vec![VK_SPACE]),   // Right arrow: what is left there.
        ] {
            let mut st = PcKeyboardState {
                visible: true,
                focus_row: row,
                focus_col: col,
                ..Default::default()
            };
            st.toggle_group(group, &mut out);
            assert!(
                expected.contains(&st.focused_key_vk()),
                "{group:?} from {row}/{col}: {:#x}",
                st.focused_key_vk()
            );
        }
    }

    #[test]
    fn choosing_keys_lets_go_of_locked_modifiers_and_tells_the_settings_once() {
        let mut st = PcKeyboardState {
            visible: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        st.toggle_modifier(VK_LCTRL, &mut out);
        st.toggle_modifier(VK_LCTRL, &mut out); // Locked.
        st.toggle_modifier(VK_LSHIFT, &mut out); // Sticky.
        assert!(!st.handle_gamepad_action(PcGamepadAction::ChooseKeys, &mut out));
        out.clear();
        // Function keys, then two to the right: stops at the last switch.
        for _ in 0..4 {
            st.handle_gamepad_action(PcGamepadAction::Right, &mut out);
        }
        st.handle_gamepad_action(PcGamepadAction::PressFocused, &mut out);
        assert_eq!(st.modifiers(), 0);
        assert_eq!(
            out.iter().map(|ev| (ev.vk, ev.down)).collect::<Vec<_>>(),
            [(VK_LSHIFT, false), (VK_LCTRL, false)]
        );
        let shown = KeyGroups {
            navigation: false,
            ..Default::default()
        };
        assert_eq!(st.take_shown_change(), Some(shown));
        assert_eq!(st.take_shown_change(), None);

        // The switches keep the controller: nothing types, and Close closes only them.
        out.clear();
        for action in [
            PcGamepadAction::Backspace,
            PcGamepadAction::Space,
            PcGamepadAction::Enter,
            PcGamepadAction::ToggleShift,
        ] {
            st.handle_gamepad_action(action, &mut out);
        }
        assert!(out.is_empty());
        assert!(!st.handle_gamepad_action(PcGamepadAction::Close, &mut out));
        assert!(st.visible && st.choosing.is_none());

        // What the settings say is shown without telling them again.
        st.set_shown(KeyGroups::default(), &mut out);
        assert_eq!(st.take_shown_change(), None);
        let mut settings = crate::config::Settings::default();
        assert_eq!(KeyGroups::from_settings(&settings), KeyGroups::default());
        shown.store(&mut settings);
        assert_eq!(KeyGroups::from_settings(&settings), shown);
    }

    #[test]
    fn the_compact_layout_offers_only_the_number_row() {
        let mut st = PcKeyboardState {
            visible: true,
            ..Default::default()
        };
        st.toggle_choosing();
        assert_eq!(st.choosing, Some(KeyGroup::Function));
        st.set_layout(PcKeyboardLayout::Compact);
        assert_eq!(st.choosing, Some(KeyGroup::Numbers));
        assert_eq!(st.offered_groups().count(), 1);
    }

    /// The keys and the header fill the panel and stay inside it, on a small phone too.
    #[test]
    fn the_keyboard_stays_on_the_screen_with_any_groups_hidden() {
        crate::theme::own_palette();
        let sizes = [
            vec2(375.0, 667.0),
            vec2(667.0, 375.0),
            vec2(568.0, 320.0),
            vec2(1024.0, 768.0),
        ];
        for (size, pad) in sizes
            .into_iter()
            .flat_map(|size| [(size, None), (size, Some(Style::Xbox))])
        {
            for shown in every_choice() {
                let ctx = Context::default();
                crate::theme::apply(&ctx);
                let screen = Rect::from_min_size(Pos2::ZERO, size);
                let mut st = PcKeyboardState::default();
                st.open(false);
                st.pad_style = pad;
                st.set_shown(shown, &mut Vec::new());
                st.toggle_choosing();
                // egui shows a new area from its second pass on, and it is in its place then.
                for _ in 0..2 {
                    let input = egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    };
                    let mut out = ctx.run_ui(input, |ui| {
                        assert!(draw(ui.ctx(), &mut st).is_empty());
                    });
                    out.textures_delta.clear();
                }
                let panel = st.last_rect.expect("drawn");
                assert!(
                    screen.contains_rect(panel),
                    "{size:?} {pad:?} {shown:?}: {panel:?}"
                );
            }
        }
    }

    /// Where there is room nothing changes; a short screen takes the space between the lines first.
    #[test]
    fn rows_get_closer_before_the_keys_get_lower() {
        let fit = RowFit {
            key: 32.0,
            line: 34.0,
            between: 13.0,
        };
        assert_eq!(fit.into_room(6, 269.0), fit);
        let closer = fit.into_room(6, 235.0);
        assert_eq!((closer.key, closer.line), (32.0, 32.0));
        assert!((closer.between - 8.6).abs() < 0.01, "{closer:?}");
        let lower = fit.into_room(6, 180.0);
        assert_eq!((lower.key, lower.between), (27.0, RowFit::MIN_BETWEEN));
        assert_eq!(fit.into_room(6, 0.0).key, RowFit::MIN_KEY);
    }

    /// One line of hints was wider than a phone and pushed the keyboard off both its sides.
    #[test]
    fn controller_hints_take_another_line_where_one_is_too_wide() {
        let widths = [50.0; 8];
        assert_eq!(hint_lines(&widths, 900.0), [8]);
        assert_eq!(hint_lines(&widths, 327.0), [5, 3]);
        assert_eq!(hint_lines(&widths, 10.0), [1; 8], "never an empty line");
    }

    #[test]
    fn text_field_follow_auto_opens_and_auto_closes_without_fighting_manual_control() {
        let mut st = PcKeyboardState::default();
        let mut out = Vec::new();

        // With OS OSK available, Desktop built-in PC keyboard does NOT auto-open.
        assert_eq!(
            st.sync_text_field(true, true, true, false, &mut out),
            TextFieldAction::None
        );
        assert!(!st.visible);

        // Reset edge, then host focuses a text field on Desktop (no OS OSK).
        st.sync_text_field(false, true, false, false, &mut out);
        assert_eq!(
            st.sync_text_field(true, true, false, false, &mut out),
            TextFieldAction::AutoOpen
        );
        assert!(st.visible && st.auto_opened);

        // Latch Ctrl while open; host lowers field -> auto-close & release Ctrl!
        st.toggle_modifier(VK_LCTRL, &mut out);
        out.clear();
        assert_eq!(
            st.sync_text_field(false, true, false, false, &mut out),
            TextFieldAction::AutoClose
        );
        assert!(!st.visible && !st.auto_opened);
        assert_eq!(st.ctrl, ModifierState::Off);
        assert_eq!(
            out,
            vec![PcKeyEvent {
                vk: VK_LCTRL,
                down: false,
                modifiers: 0,
                flags: 0
            }]
        );

        // Manual close while field stays focused does NOT reopen on continued focus.
        assert_eq!(
            st.sync_text_field(true, true, false, false, &mut out),
            TextFieldAction::AutoOpen
        );
        st.close(&mut out);
        assert_eq!(
            st.sync_text_field(true, true, false, false, &mut out),
            TextFieldAction::None
        );
        assert!(!st.visible);

        // Manually opened keyboard is NOT auto-closed when host lowers a text field.
        st.open(false);
        assert_eq!(
            st.sync_text_field(false, true, false, false, &mut out),
            TextFieldAction::None
        );
        assert!(st.visible);
    }

    #[test]
    fn pc_keyboard_draws_cleanly_when_visible() {
        crate::theme::own_palette();
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        let mut st = PcKeyboardState {
            visible: true,
            pad_style: Some(Style::Xbox),
            shift: ModifierState::Sticky,
            ..Default::default()
        };
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let events = draw(ui.ctx(), &mut st);
            assert!(events.is_empty());
        });
        assert!(!out.shapes.is_empty());
        assert!(st.last_rect.is_some());
        out.textures_delta.clear();
    }

    #[test]
    #[ignore = "writes PNGs when NIGHTJAR_PC_KB_SHOT_DIR is set"]
    fn pc_keyboard_visual_check_screenshots() {
        let Some(dir) = std::env::var_os("NIGHTJAR_PC_KB_SHOT_DIR").map(std::path::PathBuf::from)
        else {
            return;
        };
        std::fs::create_dir_all(&dir).expect("create shot dir");
        crate::theme::own_palette();
        for (name, look, pad, layout) in [
            (
                "dark-gamepad",
                Look::Night,
                Some(Style::Xbox),
                PcKeyboardLayout::Full,
            ),
            (
                "light-gamepad",
                Look::Day,
                Some(Style::PlayStation),
                PcKeyboardLayout::Full,
            ),
            (
                "dark-mouse-compact",
                Look::Night,
                None,
                PcKeyboardLayout::Compact,
            ),
        ] {
            let ctx = Context::default();
            crate::theme::apply(&ctx);
            crate::theme::set_over_video(&ctx, false);
            crate::theme::set_theme_look(&ctx, look, false);
            let (w, h) = (1280usize, 720usize);
            let mut canvas = crate::shot::Canvas::new(w, h);
            let mut st = PcKeyboardState {
                visible: true,
                shift: if name == "dark-mouse-compact" {
                    ModifierState::Off
                } else {
                    ModifierState::Sticky
                },
                ctrl: if name == "dark-gamepad" {
                    ModifierState::Locked
                } else {
                    ModifierState::Off
                },
                layout,
                focus_row: 2,
                focus_col: 4,
                pad_style: pad,
                ..Default::default()
            };
            let bg = if look == Look::Day {
                Color32::from_rgb(225, 229, 238)
            } else {
                Color32::from_rgb(22, 28, 42)
            };
            let mut last_primitives = Vec::new();
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    ui.painter().rect_filled(
                        Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32)),
                        CornerRadius::ZERO,
                        bg,
                    );
                    let _ = draw(ui.ctx(), &mut st);
                });
                canvas.update_textures(&out.textures_delta);
                out.textures_delta.clear();
                last_primitives = ctx.tessellate(out.shapes, 1.0);
            }
            canvas.paint(&last_primitives, 1.0);
            canvas.save(&dir.join(format!("pc-keyboard-check-{name}.png")));
        }
    }
}
