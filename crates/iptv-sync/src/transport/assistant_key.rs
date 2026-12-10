//! One-time transfer of a model API key over a ticket-authenticated QUIC stream.
//!
//! The target displays the QR ticket and approves the requesting device.
//! The key is sent only after that approval. The receiver acknowledges it
//! after secure storage succeeds.

use std::future::Future;
use std::time::Duration;

use iroh::Endpoint;
use iroh::endpoint::{RecvStream, SendStream};
use tokio::time::timeout;
use zeroize::Zeroizing;

use super::{
    APPROVAL_TIMEOUT, HANDSHAKE_TIMEOUT, SyncCancel, TRANSFER_TIMEOUT, TransportMode, bind,
    close_in_background, dial, flush, listen, read_control, read_msg, ticket_address,
    write_control,
};
use crate::{
    AssistantKey, AuthProof, MAX_ASSISTANT_KEY_BYTES, MAX_CONTROL_FRAME_BYTES, Refusal, SyncError,
    SyncTicket, TicketPurpose, WIRE_VERSION, WireMessage, sanitize_device_name,
};

/// Waiting receiver for one explicit assistant-key transfer.
pub struct KeyReceiver {
    endpoint: Endpoint,
    ticket: SyncTicket,
}

impl KeyReceiver {
    /// Opens a receiver and creates a one-time ticket with no model credential.
    pub async fn start(mode: TransportMode, device_name: &str) -> Result<Self, SyncError> {
        let (endpoint, ticket) = listen(
            mode,
            TicketPurpose::AssistantKey,
            &sanitize_device_name(device_name),
        )
        .await?;
        Ok(Self { endpoint, ticket })
    }

    /// Ticket to display as a QR on the receiving device.
    pub fn ticket(&self) -> &SyncTicket {
        &self.ticket
    }

    /// Waits for a device knowing the ticket and hands it to the local approval prompt.
    ///
    /// A successful transfer acknowledges only after the supplied secure write succeeds.
    /// The callback should complete synchronously when polled if a write has committed.
    pub async fn receive<Approve, Store>(
        self,
        wait: Duration,
        cancel: SyncCancel,
        approve: impl FnOnce(String) -> Approve,
        store: impl FnOnce(AssistantKey) -> Store,
    ) -> Result<(), SyncError>
    where
        Approve: Future<Output = bool>,
        Store: Future<Output = bool>,
    {
        let receive = async {
            let (connection, mut send, mut recv, device) = timeout(wait, self.accept())
                .await
                .map_err(|_| SyncError::Timeout)??;
            if !timeout(APPROVAL_TIMEOUT, approve(device))
                .await
                .unwrap_or(false)
            {
                let _ = write_control(&mut send, &WireMessage::Refused(Refusal::Declined)).await;
                flush(&mut send).await;
                return Err(SyncError::Refused(Refusal::Declined));
            }
            write_control(&mut send, &WireMessage::AssistantKeyReady).await?;
            let key = timeout(TRANSFER_TIMEOUT, read_key(&mut recv))
                .await
                .map_err(|_| SyncError::Timeout)??;
            Ok((connection, send, key))
        };
        let admitted = tokio::select! {
            biased;
            () = cancel.cancelled() => Err(SyncError::Canceled),
            result = receive => result,
        };
        let result = match admitted {
            Ok((_connection, mut send, key)) if !cancel.is_canceled() => {
                // Approval and receipt of the key complete admission. From
                // here, wait for the committed write before reporting a result.
                let saved = store(key).await;
                let _ = write_control(&mut send, &WireMessage::Received { saved }).await;
                flush(&mut send).await;
                if saved {
                    Ok(())
                } else {
                    Err(SyncError::Protocol("could not save the assistant key"))
                }
            }
            Ok(_) => Err(SyncError::Canceled),
            Err(error) => Err(error),
        };
        close_in_background(self.endpoint);
        result
    }

    async fn accept(
        &self,
    ) -> Result<(iroh::endpoint::Connection, SendStream, RecvStream, String), SyncError> {
        while let Some(incoming) = self.endpoint.accept().await {
            let checked = timeout(HANDSHAKE_TIMEOUT, async {
                let connection = incoming.await.ok()?;
                let (send, mut recv) = connection.accept_bi().await.ok()?;
                let WireMessage::Hello {
                    version: WIRE_VERSION,
                    device_name,
                    auth,
                } = read_control(&mut recv).await.ok()?
                else {
                    return None;
                };
                match &auth {
                    AuthProof::Token(token) if self.ticket.verify_token(token) => {
                        // Keep the connection alive for the caller's read/write.
                        Some((connection, send, recv, sanitize_device_name(&device_name)))
                    }
                    _ => None,
                }
            })
            .await;
            if let Ok(Some(session)) = checked {
                return Ok(session);
            }
        }
        Err(SyncError::Canceled)
    }
}

/// Sends one stored key to the explicitly selected ticket holder, after it accepts.
pub async fn send_key(
    mode: TransportMode,
    ticket: &SyncTicket,
    device_name: &str,
    key: &AssistantKey,
    wait: Duration,
    cancel: SyncCancel,
    admitted: impl FnOnce() -> bool,
) -> Result<(), SyncError> {
    let address = ticket_address(ticket, TicketPurpose::AssistantKey)?;
    let endpoint = bind(mode, false).await?;
    let send = async {
        let hello = WireMessage::Hello {
            version: WIRE_VERSION,
            device_name: sanitize_device_name(device_name),
            auth: AuthProof::Token(ticket.token),
        };
        let (_connection, mut send, mut recv) = timeout(wait, dial(&endpoint, address, &hello))
            .await
            .map_err(|_| SyncError::Timeout)??;
        match timeout(
            APPROVAL_TIMEOUT + HANDSHAKE_TIMEOUT,
            read_msg(&mut recv, MAX_CONTROL_FRAME_BYTES),
        )
        .await
        .map_err(|_| SyncError::Timeout)??
        {
            WireMessage::AssistantKeyReady => {}
            WireMessage::Refused(reason) => return Err(SyncError::Refused(reason)),
            _ => return Err(SyncError::Protocol("expected assistant key approval")),
        }
        if !admitted() {
            return Err(SyncError::Refused(Refusal::Declined));
        }
        timeout(TRANSFER_TIMEOUT, async {
            write_key(&mut send, key).await?;
            match read_msg(&mut recv, MAX_CONTROL_FRAME_BYTES).await? {
                WireMessage::Received { saved: true } => Ok(()),
                WireMessage::Received { saved: false } => Err(SyncError::Protocol(
                    "the device could not save the assistant key",
                )),
                _ => Err(SyncError::Protocol("expected assistant key receipt")),
            }
        })
        .await
        .map_err(|_| SyncError::Timeout)?
    };
    let result = tokio::select! {
        biased;
        () = cancel.cancelled() => Err(SyncError::Canceled),
        result = send => result,
    };
    close_in_background(endpoint);
    result
}

async fn read_key(recv: &mut RecvStream) -> Result<AssistantKey, SyncError> {
    const ERROR: SyncError = SyncError::Protocol("could not read the assistant key");
    let mut length = [0; 2];
    recv.read_exact(&mut length).await.map_err(|_| ERROR)?;
    let length = usize::from(u16::from_be_bytes(length));
    if !(1..=MAX_ASSISTANT_KEY_BYTES).contains(&length) {
        return Err(ERROR);
    }
    let mut key = Zeroizing::new(vec![0; length]);
    recv.read_exact(&mut key).await.map_err(|_| ERROR)?;
    AssistantKey::new(key).ok_or(ERROR)
}

async fn write_key(send: &mut SendStream, key: &AssistantKey) -> Result<(), SyncError> {
    const ERROR: SyncError = SyncError::Protocol("could not send the assistant key");
    let bytes = key.expose().as_bytes();
    let length = u16::try_from(bytes.len()).map_err(|_| ERROR)?;
    send.write_all(&length.to_be_bytes())
        .await
        .map_err(|_| ERROR)?;
    send.write_all(bytes).await.map_err(|_| ERROR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::{pending, ready};
    use tokio::sync::oneshot;

    const MODE: TransportMode = TransportMode::LoopbackOnly;
    const WAIT: Duration = Duration::from_secs(10);

    fn generated_key() -> AssistantKey {
        AssistantKey::new(Zeroizing::new(b"synthetic-model-credential".to_vec())).unwrap()
    }

    #[tokio::test]
    async fn a_key_uses_a_separate_ticket_and_is_saved_after_approval() {
        let receiver = KeyReceiver::start(MODE, "Generated TV").await.unwrap();
        let code = receiver.ticket().encode();
        let ticket = SyncTicket::decode(&code).unwrap();
        assert_eq!(ticket.purpose, TicketPurpose::AssistantKey);
        assert!(super::super::ticket_address(&ticket, TicketPurpose::Receive).is_err());
        let key = generated_key();
        assert!(!code.contains(key.expose()));
        assert!(!format!("{key:?}").contains(key.expose()));

        let (saved, received) = oneshot::channel();
        let (receive, send) = tokio::join!(
            receiver.receive(
                WAIT,
                SyncCancel::new(),
                |name| ready(name == "Generated tablet"),
                |key| ready(saved.send(key).is_ok()),
            ),
            send_key(
                MODE,
                &ticket,
                "Generated tablet",
                &key,
                WAIT,
                SyncCancel::new(),
                || true,
            ),
        );
        receive.unwrap();
        send.unwrap();
        assert_eq!(received.await.unwrap().expose(), key.expose());
    }

    #[tokio::test]
    async fn refusal_does_not_admit_a_write() {
        let receiver = KeyReceiver::start(MODE, "Generated TV").await.unwrap();
        let ticket = receiver.ticket().clone();
        let key = generated_key();
        let (receive, send) = tokio::join!(
            receiver.receive(
                WAIT,
                SyncCancel::new(),
                |_| ready(false),
                |_| async {
                    panic!("the receiver did not approve a key");
                }
            ),
            send_key(
                MODE,
                &ticket,
                "Generated tablet",
                &key,
                WAIT,
                SyncCancel::new(),
                || true,
            ),
        );
        assert_eq!(receive, Err(SyncError::Refused(Refusal::Declined)));
        assert_eq!(send, Err(SyncError::Refused(Refusal::Declined)));
    }

    #[tokio::test]
    async fn revoked_sender_authority_prevents_egress_after_receiver_approval() {
        let receiver = KeyReceiver::start(MODE, "Generated TV").await.unwrap();
        let ticket = receiver.ticket().clone();
        let key = generated_key();
        let (receive, send) = tokio::join!(
            receiver.receive(
                WAIT,
                SyncCancel::new(),
                |_| ready(true),
                |_| async { panic!("revoked sender authority cannot transmit a key") },
            ),
            send_key(
                MODE,
                &ticket,
                "Generated tablet",
                &key,
                WAIT,
                SyncCancel::new(),
                || false,
            ),
        );
        assert!(receive.is_err());
        assert_eq!(send, Err(SyncError::Refused(Refusal::Declined)));
    }

    #[tokio::test]
    async fn cancellation_during_a_committing_write_still_delivers_receipt() {
        let receiver = KeyReceiver::start(MODE, "Generated TV").await.unwrap();
        let ticket = receiver.ticket().clone();
        let cancel = SyncCancel::new();
        let key = generated_key();
        let (receive, send) = tokio::join!(
            receiver.receive(
                WAIT,
                cancel.clone(),
                |_| ready(true),
                |_| async {
                    cancel.cancel();
                    tokio::task::yield_now().await;
                    true
                },
            ),
            send_key(
                MODE,
                &ticket,
                "Generated tablet",
                &key,
                WAIT,
                SyncCancel::new(),
                || true,
            ),
        );
        receive.unwrap();
        send.unwrap();
    }

    #[tokio::test]
    async fn canceling_while_awaiting_approval_does_not_admit_a_write() {
        let receiver = KeyReceiver::start(MODE, "Generated TV").await.unwrap();
        let ticket = receiver.ticket().clone();
        let cancel = SyncCancel::new();
        let key = generated_key();
        let (receive, send) = tokio::join!(
            receiver.receive(
                WAIT,
                cancel.clone(),
                |_| {
                    cancel.cancel();
                    pending::<bool>()
                },
                |_| async { panic!("canceled approval cannot write a key") },
            ),
            send_key(
                MODE,
                &ticket,
                "Generated tablet",
                &key,
                WAIT,
                SyncCancel::new(),
                || true,
            ),
        );
        assert_eq!(receive, Err(SyncError::Canceled));
        assert!(send.is_err());
    }
}
