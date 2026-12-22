//! A connection to herdr-core (schema/README.md): its socket, or the stdio
//! of `hc connect` (`ssh host hc connect` for a remote core). It starts in
//! plain mode (JSON-RPC lines) and, unless asked otherwise, switches to
//! framed mode with `hello {"framed": true}`; calls then run side by side
//! on channel 0 and streams (event subscriptions, attaches) have their own
//! channels, paced by credit.
//!
//! One task reads the connection and routes what comes: replies to their
//! calls, notifications to the plain-mode subscriber, stream frames to
//! their channel. Another writes. When the connection ends, every pending
//! call fails with [`CoreError::Closed`] and every stream ends.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

use crate::events::{Notification, Snapshot};
use crate::frame::{self, Credit, Decoder, Frame, Lines};
use crate::types::{CoreError, Doc};

/// A byte stream both ways.
pub trait Duplex: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Duplex for T {}

/// Where the core is.
#[derive(Debug, Clone)]
pub enum Endpoint {
    /// Its socket (a named pipe on Windows).
    Socket(PathBuf),
    /// A program speaking the protocol on its stdio: `hc connect`, or
    /// `ssh host hc connect`.
    Command(roamgate_exec::process::Command),
}

/// How to connect.
#[derive(Debug, Clone)]
pub struct Options {
    /// Switch to framed mode (needed for streams on one connection).
    pub framed: bool,
    /// How long `hello` and each call may take.
    pub timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            framed: true,
            timeout: Duration::from_secs(30),
        }
    }
}

/// What a stream channel carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamItem {
    Data(Vec<u8>),
    /// Core to observer: the grid's size.
    Resize {
        cols: u16,
        rows: u16,
    },
    /// Core to viewer: the ordered size and whether this viewer leads.
    SizeControl {
        cols: u16,
        rows: u16,
        lead: bool,
    },
    /// The channel is over: the core's JSON reason.
    Closed(Value),
}

type Reply = oneshot::Sender<Result<Value, CoreError>>;

#[derive(Default)]
struct Routes {
    replies: HashMap<u64, Reply>,
    streams: HashMap<u32, mpsc::UnboundedSender<StreamItem>>,
    /// Frames for a channel whose call has not been answered yet.
    early: HashMap<u32, Vec<StreamItem>>,
    /// Plain mode: notifications, to the subscriber.
    notifications: Option<mpsc::UnboundedSender<Value>>,
    closed: Option<String>,
}

/// A connection to a core.
pub struct Client {
    hello: Value,
    framed: bool,
    timeout: Duration,
    next_id: AtomicU64,
    routes: Arc<Mutex<Routes>>,
    out: mpsc::UnboundedSender<Vec<u8>>,
    _tasks: Tasks,
    /// `hc connect`'s process, killed with the client (in a mutex: a
    /// client is shared between tasks).
    _process: Mutex<Option<roamgate_exec::process::Spawned>>,
}

/// The reader and writer, stopped with the client.
struct Tasks(Vec<tokio::task::JoinHandle<()>>);

impl Drop for Tasks {
    fn drop(&mut self) {
        for task in &self.0 {
            task.abort();
        }
    }
}

async fn open(
    endpoint: &Endpoint,
) -> Result<(Box<dyn Duplex>, Option<roamgate_exec::process::Spawned>), CoreError> {
    match endpoint {
        Endpoint::Socket(path) => {
            #[cfg(windows)]
            if roamgate_base::local_socket::is_named_pipe(&path.to_string_lossy()) {
                let pipe = roamgate_base::local_socket::connect_pipe(&path.to_string_lossy())
                    .await
                    .map_err(|error| CoreError::Closed(format!("{}: {error}", path.display())))?;
                return Ok((Box::new(pipe), None));
            }
            let stream = roamgate_base::local_socket::connect(path)
                .await
                .map_err(|error| CoreError::Closed(format!("{}: {error}", path.display())))?;
            Ok((Box::new(stream), None))
        }
        Endpoint::Command(command) => {
            let mut process = roamgate_exec::process::ProcessRunner::system()
                .spawn(command, true)
                .map_err(|error| CoreError::Closed(error.to_string()))?;
            let stdin = process
                .stdin()
                .ok_or_else(|| CoreError::Closed("no stdin".into()))?;
            let stdout = process
                .stdout()
                .ok_or_else(|| CoreError::Closed("no stdout".into()))?;
            Ok((Box::new(tokio::io::join(stdout, stdin)), Some(process)))
        }
    }
}

fn request(id: u64, method: &str, params: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

impl Client {
    /// Connects and says hello. The hello answer is kept (see
    /// [`crate::hello::check`]); a core that refuses hello is an error.
    pub async fn connect(endpoint: &Endpoint, options: &Options) -> Result<Self, CoreError> {
        let (stream, process) = open(endpoint).await?;
        let (read, mut write) = tokio::io::split(stream);
        let mut read = BufReader::new(read);
        let hello = request(0, "hello", &json!({"framed": options.framed}));
        write
            .write_all(format!("{hello}\n").as_bytes())
            .await
            .map_err(|error| CoreError::Closed(error.to_string()))?;
        let mut line = String::new();
        let answered = tokio::time::timeout(options.timeout, read.read_line(&mut line)).await;
        match answered {
            Err(_) => return Err(CoreError::Closed("no answer to hello".into())),
            Ok(Err(error)) => return Err(CoreError::Closed(error.to_string())),
            Ok(Ok(0)) => return Err(CoreError::Closed("closed before hello".into())),
            Ok(Ok(_)) => {}
        }
        let answer: Value = serde_json::from_str(&line)
            .map_err(|error| CoreError::Protocol(format!("hello: {error}")))?;
        if let Some(error) = answer.get("error") {
            return Err(CoreError::from_rpc(error));
        }
        let hello = answer["result"].clone();
        let framed = options.framed && hello["framed"].as_bool().unwrap_or(false);
        // What the reader took past hello's line belongs to the next mode.
        let leftover = read.buffer().to_vec();
        let read = read.into_inner();
        let routes = Arc::new(Mutex::new(Routes::default()));
        let (out, outgoing) = mpsc::unbounded_channel::<Vec<u8>>();
        let reader = tokio::spawn(read_loop(
            read,
            leftover,
            framed,
            routes.clone(),
            out.clone(),
        ));
        let writer = tokio::spawn(write_loop(write, outgoing));
        Ok(Self {
            hello,
            framed,
            timeout: options.timeout,
            next_id: AtomicU64::new(1),
            routes,
            out,
            _tasks: Tasks(vec![reader, writer]),
            _process: Mutex::new(process),
        })
    }

    /// The core's hello answer.
    pub fn hello(&self) -> &Value {
        &self.hello
    }

    pub fn framed(&self) -> bool {
        self.framed
    }

    /// Whether the connection is over, and why.
    pub fn closed(&self) -> Option<String> {
        self.routes.lock().expect("routes").closed.clone()
    }

    fn send(&self, bytes: Vec<u8>) -> Result<(), CoreError> {
        self.out
            .send(bytes)
            .map_err(|_| CoreError::Closed("the writer stopped".into()))
    }

    /// Sends a frame (framed mode).
    pub fn send_frame(&self, frame: &Frame) -> Result<(), CoreError> {
        self.send(frame.encode())
    }

    /// One call; its answer's `result`, or the core's error.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, CoreError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        {
            let mut routes = self.routes.lock().expect("routes");
            if let Some(why) = &routes.closed {
                return Err(CoreError::Closed(why.clone()));
            }
            routes.replies.insert(id, reply);
        }
        let message = request(id, method, &params);
        let bytes = if self.framed {
            Frame::rpc(&message).encode()
        } else {
            format!("{message}\n").into_bytes()
        };
        if let Err(error) = self.send(bytes) {
            self.routes.lock().expect("routes").replies.remove(&id);
            return Err(error);
        }
        match tokio::time::timeout(self.timeout, answer).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(CoreError::Closed("the reader stopped".into())),
            Err(_) => {
                self.routes.lock().expect("routes").replies.remove(&id);
                Err(CoreError::Closed(format!("{method}: no answer")))
            }
        }
    }

    /// Takes the frames of `channel` from now on (and those that came
    /// before its call was answered).
    pub fn stream(&self, channel: u32) -> mpsc::UnboundedReceiver<StreamItem> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let mut routes = self.routes.lock().expect("routes");
        for item in routes.early.remove(&channel).unwrap_or_default() {
            let _ = sender.send(item);
        }
        if routes.closed.is_none() {
            routes.streams.insert(channel, sender);
        }
        receiver
    }

    /// `doc.get`, on this core or `on` another machine.
    pub async fn doc_get(&self, name: &str, on: Option<&str>) -> Result<Doc, CoreError> {
        let mut params = json!({ "name": name });
        if let Some(on) = on {
            params["on"] = on.into();
        }
        let answer = self.call("doc.get", params).await?;
        serde_json::from_value(answer)
            .map_err(|error| CoreError::Protocol(format!("doc.get: {error}")))
    }

    /// `doc.set` if the document is still at `version`: its new version.
    /// A stale write fails with kind `conflict`.
    pub async fn doc_set(
        &self,
        name: &str,
        value: &Value,
        version: u64,
        on: Option<&str>,
    ) -> Result<u64, CoreError> {
        let mut params = json!({ "name": name, "value": value, "version": version });
        if let Some(on) = on {
            params["on"] = on.into();
        }
        let answer = self.call("doc.set", params).await?;
        answer["version"]
            .as_u64()
            .ok_or_else(|| CoreError::Protocol(format!("doc.set answered {answer}")))
    }

    /// `events.subscribe` with `params` (`children_of`, `docs`, `labels`,
    /// `terminal`). In plain mode the connection then carries only its
    /// notifications.
    pub async fn subscribe(&self, params: Value) -> Result<Subscription<'_>, CoreError> {
        let labels: BTreeMap<String, String> =
            serde_json::from_value(params["labels"].clone()).unwrap_or_default();
        let source = if self.framed {
            let answer = self.call("events.subscribe", params).await?;
            let channel = answer["channel"]
                .as_u64()
                .ok_or_else(|| CoreError::Protocol("events.subscribe gave no channel".into()))?
                as u32;
            let receiver = self.stream(channel);
            (
                answer,
                Source::Channel {
                    channel,
                    receiver,
                    lines: Lines::default(),
                    credit: Credit::default(),
                    queue: Default::default(),
                },
            )
        } else {
            let (sender, receiver) = mpsc::unbounded_channel();
            self.routes.lock().expect("routes").notifications = Some(sender);
            let answer = self.call("events.subscribe", params).await?;
            (answer, Source::Plain(receiver))
        };
        let (answer, source) = source;
        Ok(Subscription {
            client: self,
            snapshot: Snapshot::new(&answer, labels),
            source,
        })
    }
}

enum Source {
    Channel {
        channel: u32,
        receiver: mpsc::UnboundedReceiver<StreamItem>,
        lines: Lines,
        credit: Credit,
        queue: std::collections::VecDeque<Value>,
    },
    Plain(mpsc::UnboundedReceiver<Value>),
}

/// An event subscription: its snapshot, kept current by [`Self::next`].
pub struct Subscription<'a> {
    client: &'a Client,
    pub snapshot: Snapshot,
    source: Source,
}

impl Subscription<'_> {
    /// The next notification, applied to [`Self::snapshot`] already; None
    /// once the stream is over (reconnect for a new snapshot).
    pub async fn next(&mut self) -> Option<(Notification, crate::events::Applied)> {
        loop {
            let message = match &mut self.source {
                Source::Plain(receiver) => receiver.recv().await?,
                Source::Channel {
                    channel,
                    receiver,
                    lines,
                    credit,
                    queue,
                } => {
                    if let Some(message) = queue.pop_front() {
                        message
                    } else {
                        match receiver.recv().await? {
                            StreamItem::Data(bytes) => {
                                queue.extend(lines.push(&bytes));
                                if let Some(consumed) = credit.consumed(bytes.len()) {
                                    let _ =
                                        self.client.send_frame(&Frame::credit(*channel, consumed));
                                }
                                continue;
                            }
                            StreamItem::Closed(_) => return None,
                            _ => continue,
                        }
                    }
                }
            };
            if let Some(notification) = Notification::parse(&message) {
                let applied = self.snapshot.apply(&notification);
                return Some((notification, applied));
            }
        }
    }
}

async fn write_loop(
    mut write: tokio::io::WriteHalf<Box<dyn Duplex>>,
    mut outgoing: mpsc::UnboundedReceiver<Vec<u8>>,
) {
    while let Some(bytes) = outgoing.recv().await {
        if write.write_all(&bytes).await.is_err() || write.flush().await.is_err() {
            break;
        }
    }
}

async fn read_loop(
    mut read: tokio::io::ReadHalf<Box<dyn Duplex>>,
    leftover: Vec<u8>,
    framed: bool,
    routes: Arc<Mutex<Routes>>,
    out: mpsc::UnboundedSender<Vec<u8>>,
) {
    let mut decoder = Decoder::default();
    let mut lines = Lines::default();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut chunk = leftover;
    let why = loop {
        let result = if framed {
            decoder.push(&chunk);
            route_frames(&mut decoder, &routes)
        } else {
            for message in lines.push(&chunk) {
                route_message(message, &routes);
            }
            Ok(())
        };
        if let Err(error) = result {
            break error;
        }
        match read.read(&mut buffer).await {
            Ok(0) => break "the core closed the connection".to_owned(),
            Ok(read) => chunk = buffer[..read].to_vec(),
            Err(error) => break error.to_string(),
        }
    };
    drop(out);
    let mut routes = routes.lock().expect("routes");
    routes.closed = Some(why.clone());
    for (_, reply) in routes.replies.drain() {
        let _ = reply.send(Err(CoreError::Closed(why.clone())));
    }
    for (_, stream) in routes.streams.drain() {
        let _ = stream.send(StreamItem::Closed(json!({ "reason": why })));
    }
    routes.notifications = None;
}

fn route_frames(decoder: &mut Decoder, routes: &Mutex<Routes>) -> Result<(), String> {
    while let Some(frame) = decoder.next_frame().map_err(|error| error.to_string())? {
        if frame.channel == 0 {
            if frame.kind == frame::DATA {
                let message = serde_json::from_slice(&frame.payload).unwrap_or_default();
                route_message(message, routes);
            }
            continue;
        }
        let item = match frame.kind {
            frame::DATA => StreamItem::Data(frame.payload),
            frame::CLOSE => {
                StreamItem::Closed(serde_json::from_slice(&frame.payload).unwrap_or(Value::Null))
            }
            frame::RESIZE => match frame.size() {
                Some((cols, rows)) => StreamItem::Resize { cols, rows },
                None => continue,
            },
            frame::SIZE_CONTROL => match frame.size_control() {
                Some((cols, rows, lead)) => StreamItem::SizeControl { cols, rows, lead },
                None => continue,
            },
            _ => continue,
        };
        let mut routes = routes.lock().expect("routes");
        let closing = matches!(item, StreamItem::Closed(_));
        match routes.streams.get(&frame.channel) {
            Some(stream) => {
                let _ = stream.send(item);
                if closing {
                    routes.streams.remove(&frame.channel);
                }
            }
            None => routes.early.entry(frame.channel).or_default().push(item),
        }
    }
    Ok(())
}

fn route_message(message: Value, routes: &Mutex<Routes>) {
    let mut routes = routes.lock().expect("routes");
    let id = message.get("id").and_then(Value::as_u64);
    if let Some(id) = id
        && (message.get("result").is_some() || message.get("error").is_some())
    {
        if let Some(reply) = routes.replies.remove(&id) {
            let result = match message.get("error") {
                Some(error) => Err(CoreError::from_rpc(error)),
                None => Ok(message["result"].clone()),
            };
            let _ = reply.send(result);
        }
        return;
    }
    if let Some(notifications) = &routes.notifications {
        let _ = notifications.send(message);
    }
}
