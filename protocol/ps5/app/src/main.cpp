/*
 * Nightjar PS5 frontend - app title main (based on ps5-native-app-boilerplate).
 * Copyright (C) 2026 BlackBearReloaded (boilerplate)
 * Copyright (C) 2026 Darren / Nightjar PS5 fork contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 *
 * Step 1 of the frontend: probe the loopback bridge to the Nightjar payload
 * (127.0.0.1:9956) and show its state on screen. The scene redraws every frame
 * so the status updates live.
 */

#include "bridge_probe.hpp"
#include "demo_renderer.hpp"

#include <array>
#include <cstdio>
#include <span>

namespace
{
std::array<char, 48> banner{};
std::array<char, 48> build_label{};

void draw_scene(ps5::demo::Canvas &canvas) noexcept
{
    using ps5::demo::Color;

    nj::bridge_poll();
    const nj::BridgeSnapshot bridge = nj::bridge_snapshot();

    canvas.clear(Color::background);
    canvas.text(120, 90, "NIGHTJAR PS5", 12, Color::white);
    canvas.text(120, 250, "BRIDGE PROBE", 6, Color::cyan);

    const char *state = "BRIDGE WAITING";
    Color state_color = Color::yellow;
    if (bridge.state == nj::BridgeState::Connected)
    {
        state = "BRIDGE CONNECTED";
        state_color = Color::cyan;
    }
    else if (bridge.state == nj::BridgeState::Failed)
    {
        state = "BRIDGE FAILED";
        state_color = Color::magenta;
    }
    else if (bridge.state == nj::BridgeState::Pending)
    {
        state = "BRIDGE CONNECTING";
    }
    canvas.text(120, 430, state, 9, state_color);

    char line[64];
    std::snprintf(line, sizeof(line), "ERRNO %d", bridge.err);
    canvas.text(120, 600, line, 6, Color::white);
    std::snprintf(line, sizeof(line), "LINES %u", bridge.lines);
    canvas.text(120, 700, line, 6, Color::white);

    canvas.text(120, 880, banner.data(), 5, Color::yellow);
    if (build_label[0] != '\0')
        canvas.text(120, 960, build_label.data(), 4, Color::yellow);
}
} // namespace

int main()
{
    ps5::demo::read_asset_text("/app0/assets/banner.txt", std::span{banner}, "APP0 ASSET FAILED");
    ps5::demo::read_asset_text("/app0/build-label.txt", std::span{build_label}, "");
    for (char &character : build_label)
    {
        if (character >= 'a' && character <= 'z')
            character = static_cast<char>(character - 'a' + 'A');
    }
    ps5::demo::run_frames(draw_scene, banner.data());
}
