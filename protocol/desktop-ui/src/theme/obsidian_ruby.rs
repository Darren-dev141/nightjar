//! The design tokens under the names drawing code asks for by material: the neutral ramp and the
//! ruby of each look, high contrast, and what stays up over a stream (always night, never blurred).
//! Every value is one of `design/tokens.json`, through [`crate::ui::design_tokens`]: change it there.

use egui::Color32;

use crate::ui::design_tokens as t;

// ---------------------------------------------------------------------------
// Night, and OLED black where it has no value of its own
// ---------------------------------------------------------------------------
pub const NIGHT_CANVAS: Color32 = t::COLOR_CANVAS;
pub const NIGHT_SURFACE_LOWEST: Color32 = t::COLOR_SURFACE_LOWEST;
pub const NIGHT_SURFACE_LOW: Color32 = t::COLOR_SURFACE_LOW;
pub const NIGHT_SURFACE: Color32 = t::COLOR_SURFACE;
pub const NIGHT_SURFACE_HIGH: Color32 = t::COLOR_SURFACE_HIGH;
pub const NIGHT_SURFACE_HIGHEST: Color32 = t::COLOR_SURFACE_HIGHEST;
pub const NIGHT_SURFACE_BRIGHT: Color32 = t::COLOR_SURFACE_BRIGHT;
pub const NIGHT_ON_SURFACE: Color32 = t::COLOR_LABEL;
pub const NIGHT_ON_SURFACE_VARIANT: Color32 = t::COLOR_LABEL_SECONDARY;
pub const NIGHT_OUTLINE: Color32 = t::COLOR_OFFLINE;
pub const NIGHT_SEPARATOR: Color32 = t::TINT_SEPARATOR;
pub const NIGHT_OK: Color32 = t::COLOR_OK;
pub const NIGHT_ERROR: Color32 = t::COLOR_ERROR;

/// The one accent: what acts, and what is on.
pub const RUBY_FILL: Color32 = t::COLOR_MOON;
pub const RUBY_FILL_STRONG: Color32 = t::COLOR_MOON_LO;
pub const RUBY_ON_FILL: Color32 = t::COLOR_ON_MOON;
pub const RUBY_TEXT: Color32 = t::COLOR_MOON_INK;
pub const RUBY_SOFT: Color32 = t::COLOR_RUBY_SOFT;

// ---------------------------------------------------------------------------
// Day
// ---------------------------------------------------------------------------
pub const DAY_CANVAS: Color32 = t::DAY_COLOR_CANVAS;
pub const DAY_SURFACE: Color32 = t::DAY_COLOR_SURFACE;
pub const DAY_SURFACE_HIGH: Color32 = t::DAY_COLOR_SURFACE_HIGH;
pub const DAY_SURFACE_HIGHEST: Color32 = t::DAY_COLOR_SURFACE_HIGHEST;
pub const DAY_SURFACE_BRIGHT: Color32 = t::DAY_COLOR_SURFACE_BRIGHT;
pub const DAY_ON_SURFACE: Color32 = t::DAY_COLOR_LABEL;
pub const DAY_ON_SURFACE_VARIANT: Color32 = t::DAY_COLOR_LABEL_SECONDARY;
pub const DAY_SEPARATOR: Color32 = t::DAY_TINT_SEPARATOR;
pub const DAY_ERROR: Color32 = t::DAY_COLOR_ERROR;
pub const DAY_RUBY_TEXT: Color32 = t::DAY_COLOR_MOON_INK;
pub const DAY_RUBY_SOFT: Color32 = t::DAY_COLOR_RUBY_SOFT;

// ---------------------------------------------------------------------------
// High contrast: black surfaces with a drawn edge, text at 7:1 and more
// ---------------------------------------------------------------------------
pub const HC_CANVAS: Color32 = t::HC_COLOR_NIGHT;
pub const HC_ON_SURFACE: Color32 = t::HC_COLOR_LABEL;
pub const HC_RIM: Color32 = t::HC_COLOR_RIM;
/// Ruby in high contrast is a light one with black on it, and reads as text on black too.
pub const HC_RUBY_FILL: Color32 = t::HC_COLOR_MOON;
pub const HC_RUBY_ON_FILL: Color32 = t::HC_COLOR_ON_MOON;
pub const HC_RUBY_TEXT: Color32 = t::HC_COLOR_MOON;
pub const HC_ERROR: Color32 = t::HC_COLOR_DANGER_TEXT;

// ---------------------------------------------------------------------------
// The focus ring
// ---------------------------------------------------------------------------
pub const FOCUS_RING_WIDTH: f32 = t::FOCUS_RING_WIDTH;
pub const FOCUS_GAP: f32 = t::FOCUS_GAP;
pub const HC_FOCUS_RING_WIDTH: f32 = t::HC_FOCUS_RING_WIDTH;
pub const HC_FOCUS_GAP: f32 = t::HC_FOCUS_GAP;
pub const HC_FOCUS_RING_COLOR: Color32 = t::HC_FOCUS_RING_COLOR;

// ---------------------------------------------------------------------------
// What stays up over a stream, and the Control Center: night in every theme
// ---------------------------------------------------------------------------
pub const SURFACE_HUD_FILL: Color32 = t::SURFACE_HUD_FILL;
pub const SURFACE_HUD_RIM: Color32 = t::SURFACE_HUD_RIM;
pub const SURFACE_HUD_LABEL: Color32 = t::SURFACE_HUD_LABEL;

pub const DRAWER_PANEL_FILL: Color32 = t::SURFACE_CONTROL_CENTER_FILL;
pub const DRAWER_PANEL_RIM: Color32 = t::SURFACE_CONTROL_CENTER_RIM_TOP;
pub const DRAWER_CARD_FILL: Color32 = t::SURFACE_CONTROL_CENTER_CARD_FILL;
pub const DRAWER_CARD_ACTIVE_FILL: Color32 = t::SURFACE_CONTROL_CENTER_CARD_FILL_ON;
pub const DRAWER_CARD_ACTIVE_INK: Color32 = t::SURFACE_CONTROL_CENTER_CARD_RIM_ON;
pub const DRAWER_RAIL_FILL: Color32 = t::SURFACE_CONTROL_CENTER_RAIL_FILL;
pub const DRAWER_LABEL: Color32 = t::SURFACE_CONTROL_CENTER_LABEL;
pub const DRAWER_LABEL_SECONDARY: Color32 = t::SURFACE_CONTROL_CENTER_LABEL_SECONDARY;
pub const DRAWER_SCRIM: Color32 = t::SURFACE_CONTROL_CENTER_SCRIM;

/// The solid black panel and its edge, for high contrast.
pub const GLASS_SOLID_FILL: Color32 = HC_CANVAS;
pub const GLASS_SOLID_RIM: Color32 = HC_RIM;

// ---------------------------------------------------------------------------
// An AI agent at the controls, or paused by the person: teal and amber, apart from ruby and danger
// ---------------------------------------------------------------------------
pub const AGENT_ACTIVE_BORDER: Color32 = t::AGENT_ACTIVE_BORDER;
pub const AGENT_ACTIVE_FILL: Color32 = t::AGENT_ACTIVE_FILL;
pub const AGENT_ACTIVE_RIM: Color32 = t::AGENT_ACTIVE_RIM;
pub const AGENT_ACTIVE_INK: Color32 = t::AGENT_ACTIVE_INK;
pub const AGENT_PAUSED_BORDER: Color32 = t::AGENT_PAUSED_BORDER;
pub const AGENT_PAUSED_FILL: Color32 = t::AGENT_PAUSED_FILL;
pub const AGENT_PAUSED_RIM: Color32 = t::AGENT_PAUSED_RIM;
pub const AGENT_PAUSED_INK: Color32 = t::AGENT_PAUSED_INK;

pub const HC_AGENT_ACTIVE_BORDER: Color32 = t::HC_AGENT_ACTIVE_BORDER;
pub const HC_AGENT_ACTIVE_FILL: Color32 = HC_CANVAS;
pub const HC_AGENT_ACTIVE_RIM: Color32 = t::HC_AGENT_ACTIVE_RIM;
pub const HC_AGENT_ACTIVE_INK: Color32 = HC_ON_SURFACE;
pub const HC_AGENT_PAUSED_BORDER: Color32 = t::HC_AGENT_PAUSED_BORDER;
pub const HC_AGENT_PAUSED_FILL: Color32 = HC_CANVAS;
pub const HC_AGENT_PAUSED_RIM: Color32 = t::HC_AGENT_PAUSED_RIM;
pub const HC_AGENT_PAUSED_INK: Color32 = HC_ON_SURFACE;
