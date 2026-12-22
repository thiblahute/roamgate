//! The one writer of a machine's layout document in this process: edits
//! queue up and run one at a time; each reads the document, applies its
//! change and writes it at the version it read, and on `conflict` (the
//! app, Herdr Mobile or another Roamgate wrote meanwhile) reads again and
//! applies the change again. Closing ends the terminals that closed, once
//! the document no longer shows them.

use std::sync::Arc;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use super::{Closed, DOC, Document, EditError};
use crate::client::Client;
use crate::types::{CoreError, ErrorKind};

/// How many times an edit is tried against a document that keeps moving.
pub const ATTEMPTS: usize = 8;

/// Why an edit failed.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutError {
    Edit(EditError),
    Core(CoreError),
    /// Still conflicting after [`ATTEMPTS`] tries.
    Busy,
    /// The document is no layout: what is wrong with it.
    Unreadable(String),
    /// The actor stopped.
    Stopped,
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Edit(error) => error.fmt(f),
            Self::Core(error) => error.fmt(f),
            Self::Busy => write!(f, "the layout kept changing; try again"),
            Self::Unreadable(why) => write!(f, "the layout document does not read: {why}"),
            Self::Stopped => write!(f, "the layout writer stopped"),
        }
    }
}

/// The document and its version, as read or written.
#[derive(Debug, Clone, PartialEq)]
pub struct Versioned {
    pub document: Document,
    pub version: u64,
}

/// Reads the layout document of this core (or `on` another machine); a
/// document never written is empty.
pub async fn read(client: &Client, on: Option<&str>) -> Result<Versioned, LayoutError> {
    let doc = client.doc_get(DOC, on).await.map_err(LayoutError::Core)?;
    let document = if doc.value.is_null() {
        Document::default()
    } else {
        serde_json::from_value(doc.value)
            .map_err(|error| LayoutError::Unreadable(error.to_string()))?
    };
    Ok(Versioned {
        document,
        version: doc.version,
    })
}

/// A change: applied to the document as read, it answers a value.
pub type Change = Box<dyn FnMut(&mut Document) -> Result<Value, EditError> + Send>;

/// Applies `change` until a write at the version read succeeds.
pub async fn edit(
    client: &Client,
    on: Option<&str>,
    mut change: Change,
) -> Result<(Versioned, Value), LayoutError> {
    for _ in 0..ATTEMPTS {
        let read = read(client, on).await?;
        let mut document = read.document.clone();
        let answer = change(&mut document).map_err(LayoutError::Edit)?;
        if document == read.document {
            return Ok((read, answer));
        }
        let value = serde_json::to_value(&document)
            .map_err(|error| LayoutError::Unreadable(error.to_string()))?;
        match client.doc_set(DOC, &value, read.version, on).await {
            Ok(version) => return Ok((Versioned { document, version }, answer)),
            Err(error) if error.is(&ErrorKind::Conflict) => continue,
            Err(error) => return Err(LayoutError::Core(error)),
        }
    }
    Err(LayoutError::Busy)
}

struct Job {
    change: Change,
    reply: oneshot::Sender<Result<(Versioned, Value), LayoutError>>,
}

/// The writer of one machine's layout.
#[derive(Clone)]
pub struct Layout {
    jobs: mpsc::UnboundedSender<Job>,
    client: Arc<Client>,
    on: Option<String>,
}

impl Layout {
    /// Starts the writer for this core's layout, or `on` another machine's.
    pub fn spawn(client: Arc<Client>, on: Option<String>) -> Self {
        let (jobs, mut queue) = mpsc::unbounded_channel::<Job>();
        let writer = client.clone();
        let machine = on.clone();
        tokio::spawn(async move {
            while let Some(job) = queue.recv().await {
                let result = edit(&writer, machine.as_deref(), job.change).await;
                let _ = job.reply.send(result);
            }
        });
        Self { jobs, client, on }
    }

    /// The document as the core has it now.
    pub async fn read(&self) -> Result<Versioned, LayoutError> {
        read(&self.client, self.on.as_deref()).await
    }

    /// Queues a change and waits for it to be written.
    pub async fn edit(
        &self,
        change: impl FnMut(&mut Document) -> Result<Value, EditError> + Send + 'static,
    ) -> Result<(Versioned, Value), LayoutError> {
        let (reply, answer) = oneshot::channel();
        self.jobs
            .send(Job {
                change: Box::new(change),
                reply,
            })
            .map_err(|_| LayoutError::Stopped)?;
        answer.await.map_err(|_| LayoutError::Stopped)?
    }

    /// Runs a close (`close_pane`, `close_tab`, `close_space`), then ends
    /// the terminals that closed (one already gone is no error).
    pub async fn close(
        &self,
        close: impl Fn(&mut Document) -> Result<Closed, EditError> + Send + 'static,
    ) -> Result<(Versioned, Closed), LayoutError> {
        let (written, answer) = self
            .edit(move |document| {
                let closed = close(document)?;
                Ok(json!({ "terminals": closed.terminals, "tab": closed.tab, "space": closed.space }))
            })
            .await?;
        let closed = Closed {
            terminals: serde_json::from_value(answer["terminals"].clone()).unwrap_or_default(),
            tab: answer["tab"].as_bool().unwrap_or(false),
            space: answer["space"].as_bool().unwrap_or(false),
        };
        for terminal in &closed.terminals {
            let terminal = super::qualify(terminal, self.on.as_deref());
            match self
                .client
                .call("terminal.kill", json!({ "terminal": terminal }))
                .await
            {
                Ok(_) => {}
                Err(error) if error.is(&ErrorKind::NotFound) || error.is(&ErrorKind::Finished) => {}
                Err(error) => return Err(LayoutError::Core(error)),
            }
        }
        Ok((written, closed))
    }
}
