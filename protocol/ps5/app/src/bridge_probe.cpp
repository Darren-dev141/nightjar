/*
 * Nightjar PS5 frontend - loopback bridge probe (Nightjar fork addition).
 * SPDX-License-Identifier: GPL-3.0-or-later
 *
 * Built on ps5-native-app-boilerplate (Copyright (C) 2026 BlackBearReloaded).
 * Frame-counted (no chrono: the title runtime has no C++ steady_clock).
 */
#include "bridge_probe.hpp"

#include <arpa/inet.h>
#include <cerrno>
#include <cstddef>
#include <fcntl.h>
#include <netinet/in.h>
#include <poll.h>
#include <sys/socket.h>
#include <unistd.h>

namespace nj
{
namespace
{
constexpr std::uint16_t kPort = 9956;
constexpr unsigned kConnectEvery = 20; // polls between connect attempts
constexpr unsigned kPingEvery = 15;    // polls between PINGs
constexpr unsigned kPendingLimit = 600;

int g_sock = -1;
BridgeSnapshot g_snap{BridgeState::Waiting, 0, 0};
unsigned g_polls_since_attempt = kConnectEvery;
unsigned g_polls_since_ping = 0;
unsigned g_pending_polls = 0;
char g_recv[256];
std::size_t g_recv_len = 0;

void drop_socket(BridgeState state, int err) noexcept
{
    if (g_sock >= 0)
        ::close(g_sock);
    g_sock = -1;
    g_recv_len = 0;
    g_snap.state = state;
    g_snap.err = err;
}

void try_connect() noexcept
{
    g_polls_since_attempt = 0;
    const int s = ::socket(AF_INET, SOCK_STREAM, 0);
    if (s < 0)
    {
        g_snap.state = BridgeState::Failed;
        g_snap.err = errno;
        return;
    }
    const int flags = ::fcntl(s, F_GETFL, 0);
    (void)::fcntl(s, F_SETFL, flags | O_NONBLOCK);
    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_port = htons(kPort);
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    const int rc = ::connect(s, reinterpret_cast<const sockaddr *>(&addr), sizeof(addr));
    if (rc == 0)
    {
        g_sock = s;
        g_recv_len = 0;
        g_snap = {BridgeState::Connected, 0, 0};
        g_polls_since_ping = 0;
        return;
    }
    if (errno == EINPROGRESS)
    {
        g_sock = s;
        g_snap.state = BridgeState::Pending;
        g_pending_polls = 0;
        return;
    }
    g_snap.state = BridgeState::Failed;
    g_snap.err = errno;
    ::close(s);
}

void count_lines() noexcept
{
    std::size_t consumed = 0;
    for (std::size_t i = 0; i < g_recv_len; ++i)
    {
        if (g_recv[i] == '\n')
        {
            ++g_snap.lines;
            consumed = i + 1;
        }
    }
    if (consumed > 0)
    {
        for (std::size_t i = consumed; i < g_recv_len; ++i)
            g_recv[i - consumed] = g_recv[i];
        g_recv_len -= consumed;
    }
    if (g_recv_len == sizeof(g_recv))
        g_recv_len = 0; // no line end in a full buffer: drop it
}
} // namespace

void bridge_poll() noexcept
{
    if (g_sock < 0)
    {
        if (++g_polls_since_attempt >= kConnectEvery)
            try_connect();
        return;
    }

    if (g_snap.state == BridgeState::Pending)
    {
        pollfd pfd{g_sock, POLLOUT, 0};
        const int ready = ::poll(&pfd, 1, 0);
        if (ready > 0)
        {
            int so_err = 0;
            socklen_t len = sizeof(so_err);
            (void)::getsockopt(g_sock, SOL_SOCKET, SO_ERROR, &so_err, &len);
            if (so_err == 0)
            {
                g_recv_len = 0;
                g_snap = {BridgeState::Connected, 0, 0};
                g_polls_since_ping = 0;
            }
            else
            {
                drop_socket(BridgeState::Failed, so_err);
            }
        }
        else if (ready < 0)
        {
            drop_socket(BridgeState::Failed, errno);
        }
        else if (++g_pending_polls > kPendingLimit)
        {
            drop_socket(BridgeState::Failed, ETIMEDOUT);
        }
        return;
    }

    for (;;)
    {
        const ssize_t n =
            ::recv(g_sock, g_recv + g_recv_len, sizeof(g_recv) - g_recv_len, MSG_DONTWAIT);
        if (n > 0)
        {
            g_recv_len += static_cast<std::size_t>(n);
            count_lines();
            continue;
        }
        if (n == 0)
        {
            drop_socket(BridgeState::Waiting, 0);
            return;
        }
        if (errno == EAGAIN || errno == EWOULDBLOCK)
            break;
        drop_socket(BridgeState::Failed, errno);
        return;
    }

    if (++g_polls_since_ping >= kPingEvery)
    {
        g_polls_since_ping = 0;
        const char ping[] = "PING\n";
        (void)!::send(g_sock, ping, sizeof(ping) - 1, MSG_NOSIGNAL);
    }
}

BridgeSnapshot bridge_snapshot() noexcept
{
    return g_snap;
}
} // namespace nj
