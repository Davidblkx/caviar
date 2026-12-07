//! In-process fan-out of live updates to `GET /api/v1/stream` subscribers.

use caviar_protocol::sse::SseEvent;
use tokio::sync::broadcast;

/// Slow subscribers that fall this far behind skip ahead (and should refetch).
pub const SSE_CAPACITY: usize = 256;

#[derive(Debug, Clone)]
pub struct SseHub {
    tx: broadcast::Sender<SseEvent>,
}

impl Default for SseHub {
    fn default() -> Self {
        Self::new()
    }
}

impl SseHub {
    pub fn new() -> Self {
        Self {
            tx: broadcast::channel(SSE_CAPACITY).0,
        }
    }

    /// Broadcasts to current subscribers; a no-op when nobody is listening.
    pub fn send(&self, event: SseEvent) {
        let _ = self.tx.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<SseEvent> {
        self.tx.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fans_out_to_subscribers() {
        let hub = SseHub::new();
        hub.send(SseEvent::DomainChanged {
            domain: "lost".into(),
        });
        let (mut a, mut b) = (hub.subscribe(), hub.subscribe());
        hub.send(SseEvent::DomainChanged {
            domain: "finance".into(),
        });
        for rx in [&mut a, &mut b] {
            assert_eq!(
                rx.recv().await.unwrap(),
                SseEvent::DomainChanged {
                    domain: "finance".into()
                }
            );
        }
    }
}
