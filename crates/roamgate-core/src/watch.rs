//! A subscription that outlives its connection: connect, subscribe, pass
//! on the snapshot and each notification; when the connection ends, say
//! so, wait (0.5 s, doubling to 10 s; back to 0.5 s once a connection
//! worked) and start again with a fresh snapshot, since `seq` restarts
//! with each core process.

use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc;

use crate::client::{Client, Endpoint, Options};
use crate::events::{Applied, Notification, Snapshot};

/// What a watch says.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// Connected (again): everything as it is now. Read documents again.
    Snapshot(Snapshot),
    Notification(Notification, Applied),
    /// The connection is down or could not be made: why.
    Down(String),
}

const FIRST_RETRY: Duration = Duration::from_millis(500);
const LAST_RETRY: Duration = Duration::from_secs(10);

/// The next wait after `last`.
pub fn backoff(last: Duration) -> Duration {
    (last * 2).clamp(FIRST_RETRY, LAST_RETRY)
}

/// Watches `endpoint` with `events.subscribe` `params` until the receiver
/// is dropped.
pub fn watch(endpoint: Endpoint, options: Options, params: Value) -> mpsc::Receiver<Update> {
    let (updates, receiver) = mpsc::channel(256);
    tokio::spawn(async move {
        let mut wait = FIRST_RETRY;
        loop {
            let why = match Client::connect(&endpoint, &options).await {
                Ok(client) => match client.subscribe(params.clone()).await {
                    Ok(mut subscription) => {
                        wait = FIRST_RETRY;
                        if updates
                            .send(Update::Snapshot(subscription.snapshot.clone()))
                            .await
                            .is_err()
                        {
                            return;
                        }
                        while let Some((notification, applied)) = subscription.next().await {
                            if updates
                                .send(Update::Notification(notification, applied))
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                        client
                            .closed()
                            .unwrap_or_else(|| "the subscription ended".into())
                    }
                    Err(error) => error.to_string(),
                },
                Err(error) => error.to_string(),
            };
            if updates.send(Update::Down(why)).await.is_err() {
                return;
            }
            tokio::time::sleep(wait).await;
            wait = backoff(wait);
        }
    });
    receiver
}
