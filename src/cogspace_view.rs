//! Cogspace: a RustDesk session without a window of its own (`--cogspace-view <id> --password <password>`).
//!
//! The Cogspace app shows the other person's screen inside its own window. This process connects as usual (same
//! server, same password, same clipboard and files), but hands each video frame, still encoded, to the app instead
//! of drawing it, and takes the mouse and keyboard back from the app.
//!
//! The app talks to it over one loopback TCP connection. On start the process prints one line on stdout,
//! `COGSPACE_VIEW <port> <token>`; the app connects to 127.0.0.1:<port> and sends the token as its first line.
//! Then:
//! - to the app, frames of `[u32 length, big endian][u8 kind][payload]`:
//!   kind 1, video: `[u8 display][u8 codec][u8 key][i64 pts, big endian][encoded data]`
//!     (codec: 1 vp8, 2 vp9, 3 av1, 4 h264, 5 h265);
//!   kind 2, JSON: `{"displays":[{x,y,width,height}],"current":n}`, `{"connected":true}`, `{"closed":"<why>"}`,
//!   `{"message":{"type","title","text"}}` (what RustDesk would show in a box).
//! - from the app, one JSON object per line: `{"t":"mouse",...}`, `{"t":"key",...}`, `{"t":"text","text":...}`,
//!   `{"t":"refresh","display":n}` (asks for a key frame), `{"t":"close"}`.
//!
//! Only one app, only on 127.0.0.1, only with the token; the process ends when that connection closes.

use crate::{
    common::input::*,
    flutter::FlutterHandler,
    ui_session_interface::{io_loop, Session},
};
use base::message_proto::*;
use hbb_common::{log, protobuf::Message as _};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

lazy_static::lazy_static! {
    static ref OUTPUT: Mutex<Option<TcpStream>> = Mutex::new(None);
}
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// True in a `--cogspace-view` process: frames go to the app and are not decoded here.
#[inline]
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

fn send(kind: u8, payload: &[u8]) {
    let mut out = OUTPUT.lock().unwrap();
    let Some(stream) = out.as_mut() else {
        return;
    };
    let mut packet = Vec::with_capacity(5 + payload.len());
    packet.extend_from_slice(&((payload.len() + 1) as u32).to_be_bytes());
    packet.push(kind);
    packet.extend_from_slice(payload);
    if stream.write_all(&packet).is_err() {
        // The app is gone: nothing else to do here
        std::process::exit(0);
    }
}

fn send_json(value: Value) {
    send(2, value.to_string().as_bytes());
}

/// A video frame from the peer: passed on, still encoded.
pub fn frame(vf: &VideoFrame) {
    let (codec, frames) = match &vf.union {
        Some(video_frame::Union::Vp8s(f)) => (1u8, &f.frames),
        Some(video_frame::Union::Vp9s(f)) => (2, &f.frames),
        Some(video_frame::Union::Av1s(f)) => (3, &f.frames),
        Some(video_frame::Union::H264s(f)) => (4, &f.frames),
        Some(video_frame::Union::H265s(f)) => (5, &f.frames),
        _ => return,
    };
    for f in frames.iter() {
        let mut payload = Vec::with_capacity(11 + f.data.len());
        payload.push(vf.display as u8);
        payload.push(codec);
        payload.push(f.key as u8);
        payload.extend_from_slice(&f.pts.to_be_bytes());
        payload.extend_from_slice(&f.data);
        send(1, &payload);
    }
}

/// The peer's screens (on login): the app places the mouse with them.
pub fn peer_info(pi: &PeerInfo) {
    let displays: Vec<Value> = pi
        .displays
        .iter()
        .map(|d| json!({ "x": d.x, "y": d.y, "width": d.width, "height": d.height }))
        .collect();
    send_json(json!({ "displays": displays, "current": pi.current_display }));
}

/// The peer moved to another screen, or its size changed.
pub fn switch_display(s: &SwitchDisplay) {
    send_json(json!({
        "switch": { "display": s.display, "x": s.x, "y": s.y, "width": s.width, "height": s.height }
    }));
}

pub fn connected() {
    send_json(json!({ "connected": true }));
}

/// A message RustDesk would show in a box (an error, a wrong password, a lost connection).
pub fn message(kind: &str, title: &str, text: &str) {
    send_json(json!({ "message": { "type": kind, "title": title, "text": text } }));
}

pub fn closed(why: &str) {
    send_json(json!({ "closed": why }));
}

fn flag(v: &Value, name: &str) -> bool {
    v.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn int(v: &Value, name: &str) -> i32 {
    v.get(name).and_then(Value::as_i64).unwrap_or(0) as i32
}

fn handle(session: &Session<FlutterHandler>, v: &Value) {
    let (alt, ctrl, shift, command) = (flag(v, "alt"), flag(v, "ctrl"), flag(v, "shift"), flag(v, "meta"));
    match v.get("t").and_then(Value::as_str) {
        Some("mouse") => {
            let kind = match v.get("kind").and_then(Value::as_str) {
                Some("down") => MOUSE_TYPE_DOWN,
                Some("up") => MOUSE_TYPE_UP,
                Some("wheel") => MOUSE_TYPE_WHEEL,
                _ => MOUSE_TYPE_MOVE,
            };
            let button = match v.get("button").and_then(Value::as_str) {
                Some("right") => MOUSE_BUTTON_RIGHT,
                Some("middle") => MOUSE_BUTTON_WHEEL,
                Some("back") => MOUSE_BUTTON_BACK,
                Some("forward") => MOUSE_BUTTON_FORWARD,
                _ => MOUSE_BUTTON_LEFT,
            };
            let mask = if kind == MOUSE_TYPE_DOWN || kind == MOUSE_TYPE_UP {
                kind | (button << 3)
            } else {
                kind
            };
            session.send_mouse(mask, int(v, "x"), int(v, "y"), alt, ctrl, shift, command);
        }
        Some("key") => {
            // A key by its RustDesk name (e.g. "VK_RETURN") or a single character
            if let Some(name) = v.get("name").and_then(Value::as_str) {
                let down = flag(v, "down");
                session.input_key(name, down, false, alt, ctrl, shift, command);
            }
        }
        Some("text") => {
            if let Some(text) = v.get("text").and_then(Value::as_str) {
                if !text.is_empty() && text.len() <= 4096 {
                    session.input_string(text);
                }
            }
        }
        Some("refresh") => {
            session.refresh_video(int(v, "display"));
        }
        Some("close") => {
            session.close();
            std::process::exit(0);
        }
        _ => {}
    }
}

/// Runs a `--cogspace-view` process: never returns.
pub fn run(id: String, password: String) -> ! {
    ACTIVE.store(true, Ordering::Relaxed);
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(err) => {
            log::error!("cogspace view: cannot listen: {}", err);
            std::process::exit(1);
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let token: String = {
        use hbb_common::rand::{distributions::Alphanumeric, Rng};
        hbb_common::rand::thread_rng()
            .sample_iter(&Alphanumeric)
            .take(32)
            .map(char::from)
            .collect()
    };
    println!("COGSPACE_VIEW {} {}", port, token);
    let _ = std::io::stdout().flush();

    // Only the app that started us: the first connection that knows the token, within 20 s
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            if reader.read_line(&mut line).is_ok() && line.trim_end() == token {
                tx.send((stream, reader)).ok();
                return;
            }
        }
    });
    let Ok((stream, reader)) = rx.recv_timeout(std::time::Duration::from_secs(20)) else {
        log::error!("cogspace view: the app did not connect");
        std::process::exit(1);
    };
    stream.set_nodelay(true).ok();
    *OUTPUT.lock().unwrap() = Some(stream);

    let session_id = hbb_common::uuid::Uuid::new_v4();
    let session = match crate::flutter::session_add(
        &session_id,
        &id,
        false,
        false,
        false,
        false,
        false,
        "",
        false,
        password,
        false,
        None,
        "",
    ) {
        Ok(session) => session,
        Err(err) => {
            closed(&err.to_string());
            std::process::exit(1);
        }
    };
    // A codec the app's browser decodes everywhere
    session
        .lc
        .write()
        .unwrap()
        .set_option("codec-preference".to_owned(), "vp9".to_owned());
    let input: Arc<Session<FlutterHandler>> = session.clone();
    std::thread::spawn(move || {
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                handle(&input, &v);
            }
        }
        // The app closed the connection
        input.close();
        std::process::exit(0);
    });
    let session = (*session).clone();
    let round = session.connection_round_state.lock().unwrap().new_round();
    io_loop(session, round);
    closed("ended");
    std::process::exit(0);
}
