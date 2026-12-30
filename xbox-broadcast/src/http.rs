// Copyright (C) rtm516 and other MCXboxBroadcast contributors (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! HTTP behind a trait so every network consumer can be tested with a fake.
//! Part of perforizon-xbox-broadcast, GPL-3.0-only (see LICENSE).

use serde::{de::DeserializeOwned, Serialize};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub timeout: Duration,
}

impl Request {
    pub fn new(method: &'static str, url: impl Into<String>) -> Self {
        Request {
            method,
            url: url.into(),
            headers: vec![],
            body: vec![],
            timeout: Duration::from_secs(30),
        }
    }
    pub fn get(url: impl Into<String>) -> Self {
        Self::new("GET", url)
    }
    pub fn post(url: impl Into<String>) -> Self {
        Self::new("POST", url)
    }
    pub fn put(url: impl Into<String>) -> Self {
        Self::new("PUT", url)
    }
    pub fn delete(url: impl Into<String>) -> Self {
        Self::new("DELETE", url)
    }
    pub fn header(mut self, k: &str, v: impl Into<String>) -> Self {
        self.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(k));
        self.headers.push((k.to_string(), v.into()));
        self
    }
    pub fn json<T: Serialize>(mut self, v: &T) -> Self {
        self.body = serde_json::to_vec(v).expect("serializable body");
        self.header("Content-Type", "application/json")
    }
    pub fn form(mut self, pairs: &[(&str, &str)]) -> Self {
        let body: Vec<String> = pairs
            .iter()
            .map(|(k, v)| format!("{}={}", enc(k), enc(v)))
            .collect();
        self.body = body.join("&").into_bytes();
        self.header("Content-Type", "application/x-www-form-urlencoded")
    }
    pub fn get_header(&self, k: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.as_str())
    }
    /// Path followed directly by the query (no `?`), exactly what the signed-request policy hashes.
    pub fn path_and_query(&self) -> String {
        let rest = self.url.split_once("://").map(|x| x.1).unwrap_or(&self.url);
        let after_host = rest.find('/').map(|i| &rest[i..]).unwrap_or("/");
        match after_host.split_once('?') {
            Some((p, q)) => format!("{p}{q}"),
            None => after_host.to_string(),
        }
    }
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16, body: &str) -> Self {
        Response {
            status,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        }
    }
    pub fn with_header(mut self, k: &str, v: &str) -> Self {
        self.headers.push((k.to_string(), v.to_string()));
        self
    }
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, String> {
        serde_json::from_slice(&self.body)
            .map_err(|e| format!("bad json (status {}): {e}", self.status))
    }
    pub fn header(&self, k: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.as_str())
    }
}

/// Transport errors only; HTTP error statuses are returned as normal responses.
pub trait Http: Send + Sync {
    fn send(&self, req: Request) -> Result<Response, String>;
}

pub struct UreqHttp {
    agent: ureq::Agent,
}

impl UreqHttp {
    pub fn shared() -> Result<Arc<dyn Http>, String> {
        let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
        let agent = ureq::AgentBuilder::new()
            .tls_connector(Arc::new(tls))
            .max_idle_connections(0)
            .build();
        Ok(Arc::new(UreqHttp { agent }))
    }
}

impl Http for UreqHttp {
    fn send(&self, req: Request) -> Result<Response, String> {
        let mut r = self
            .agent
            .request(req.method, &req.url)
            .timeout(req.timeout);
        for (k, v) in &req.headers {
            r = r.set(k, v);
        }
        let res = if req.body.is_empty() && (req.method == "GET" || req.method == "DELETE") {
            r.call()
        } else {
            r.send_bytes(&req.body)
        };
        let resp = match res {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(ureq::Error::Transport(t)) => return Err(t.to_string()),
        };
        let headers = resp
            .headers_names()
            .into_iter()
            .filter_map(|n| resp.header(&n).map(|v| (n.clone(), v.to_string())))
            .collect();
        let status = resp.status();
        let mut body = Vec::new();
        use std::io::Read;
        resp.into_reader()
            .take(32 << 20)
            .read_to_end(&mut body)
            .map_err(|e| e.to_string())?;
        Ok(Response {
            status,
            headers,
            body,
        })
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::sync::Mutex;

    type Handler = Box<dyn FnMut(&Request) -> Response + Send>;

    /// Records every request and answers through a closure.
    pub struct FakeHttp {
        pub log: Mutex<Vec<Request>>,
        handler: Mutex<Handler>,
    }

    impl FakeHttp {
        pub fn new(f: impl FnMut(&Request) -> Response + Send + 'static) -> Arc<FakeHttp> {
            Arc::new(FakeHttp {
                log: Mutex::new(vec![]),
                handler: Mutex::new(Box::new(f)),
            })
        }
        pub fn requests(&self) -> Vec<Request> {
            self.log.lock().unwrap().clone()
        }
    }

    impl Http for FakeHttp {
        fn send(&self, req: Request) -> Result<Response, String> {
            let resp = (self.handler.lock().unwrap())(&req);
            self.log.lock().unwrap().push(req);
            Ok(resp)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_and_query_joins_without_question_mark() {
        let r = Request::get(
            "https://profile.xboxlive.com/users/me/profile/settings?settings=Gamertag",
        );
        assert_eq!(
            r.path_and_query(),
            "/users/me/profile/settingssettings=Gamertag"
        );
        assert_eq!(
            Request::post("https://sisu.xboxlive.com/authorize").path_and_query(),
            "/authorize"
        );
    }

    #[test]
    fn form_encoding() {
        let r = Request::post("https://x/").form(&[
            ("scope", "service::user.auth.xboxlive.com::MBI_SSL"),
            ("a", "b c"),
        ]);
        assert_eq!(
            String::from_utf8(r.body).unwrap(),
            "scope=service%3A%3Auser.auth.xboxlive.com%3A%3AMBI_SSL&a=b%20c"
        );
    }
}
