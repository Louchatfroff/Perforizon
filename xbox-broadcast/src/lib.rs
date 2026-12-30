// Copyright (C) rtm516 and other MCXboxBroadcast contributors (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! perforizon-xbox-broadcast: makes a Bedrock server show up as a joinable Xbox session.
//! GPL-3.0-only. Derived from MCXboxBroadcast (https://github.com/MCXboxBroadcast/Broadcaster),
//! see README.md and LICENSE.

pub mod app;
pub mod auth;
pub mod config;
pub mod friends;
pub mod http;
pub mod nethernet;
pub mod raknet;
pub mod relay;
pub mod rta;
pub mod session;
pub mod sign;
pub mod signaling;
pub mod store;
pub mod util;
