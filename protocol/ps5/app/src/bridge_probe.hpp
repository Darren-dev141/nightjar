/*
 * Nightjar PS5 frontend - loopback bridge probe (Nightjar fork addition).
 * SPDX-License-Identifier: GPL-3.0-or-later
 *
 * Built on ps5-native-app-boilerplate (Copyright (C) 2026 BlackBearReloaded).
 * Non-blocking probe for the payload<->title bridge on 127.0.0.1:9956: greets
 * with NJPS5-BRIDGE-1 from the payload side, then PING/PONG lines.
 */
#pragma once

#include <cstdint>

namespace nj
{
enum class BridgeState : int
{
    Waiting = 0,
    Pending = 1,
    Connected = 2,
    Failed = 3,
};

struct BridgeSnapshot
{
    BridgeState state;
    int err;
    unsigned lines;
};

// Polls the bridge once; safe (and cheap) to call every frame.
void bridge_poll() noexcept;
BridgeSnapshot bridge_snapshot() noexcept;
} // namespace nj
