//! Native secure storage, model and paired transfer adapters for the assistant.

use futures_channel::oneshot;
use iptv_core::sports::profile::SourceProfile;
use iptv_import::CancelToken;
use iptv_runtime::{
    Runtime,
    assistant::{AssistantError, PreparedRequest},
};
use zeroize::Zeroizing;

#[cfg(not(target_family = "wasm"))]
use super::native::credential_key::assistant as credential;
#[cfg(not(target_family = "wasm"))]
use iptv_sync::{
    AssistantKey, SyncTicket, TicketPurpose,
    transport::{
        SyncCancel, TransportMode,
        assistant_key::{KeyReceiver, send_key},
    },
};
#[cfg(not(target_family = "wasm"))]
use std::time::Duration;

pub(crate) async fn paste_key(owner: &Runtime) -> Result<(), AssistantError> {
    #[cfg(not(target_family = "wasm"))]
    {
        let authority = owner.assistant_admin_authority().await?;
        let text = Zeroizing::new(nsh_core::prelude::clipboard_text().await);
        let key = AssistantKey::new(Zeroizing::new(text.trim().as_bytes().to_vec()))
            .ok_or(AssistantError::InvalidKey)?;
        owner
            .run_assistant_task(credential::save(key, authority))
            .await
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = owner;
        Err(AssistantError::CredentialStore)
    }
}

pub(crate) async fn remove_key(owner: &Runtime) -> Result<(), AssistantError> {
    #[cfg(not(target_family = "wasm"))]
    {
        let authority = owner.assistant_admin_authority().await?;
        owner
            .run_assistant_task(credential::remove(authority))
            .await
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = owner;
        Err(AssistantError::CredentialStore)
    }
}

pub(crate) async fn has_key(owner: &Runtime) -> Result<bool, AssistantError> {
    #[cfg(not(target_family = "wasm"))]
    {
        let authority = owner.assistant_admin_authority().await?;
        owner
            .run_assistant_task(async move {
                if !authority() {
                    return Err(AssistantError::Locked);
                }
                Ok(credential::load().await?.is_some())
            })
            .await
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = owner;
        Ok(false)
    }
}

pub(crate) async fn propose(
    owner: &Runtime,
    prepared: PreparedRequest,
) -> Result<SourceProfile, AssistantError> {
    #[cfg(not(target_family = "wasm"))]
    {
        let authority = owner.assistant_admin_authority().await?;
        owner
            .run_assistant_task(async move {
                let key = credential::load()
                    .await?
                    .ok_or(AssistantError::InvalidKey)?;
                if !authority() {
                    return Err(AssistantError::Locked);
                }
                iptv_runtime::assistant::ModelClient::new()?
                    .propose(&key, &prepared, authority)
                    .await
            })
            .await
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = (owner, prepared);
        Err(AssistantError::ModelUnavailable)
    }
}

pub(crate) struct KeyDestination {
    pub(crate) name: String,
    #[cfg(not(target_family = "wasm"))]
    ticket: SyncTicket,
}

pub(crate) fn key_destination(code: String) -> Result<KeyDestination, AssistantError> {
    let code = Zeroizing::new(code);
    #[cfg(not(target_family = "wasm"))]
    {
        let ticket = SyncTicket::decode(&code)
            .ok()
            .filter(|ticket| ticket.purpose == TicketPurpose::AssistantKey)
            .ok_or(AssistantError::Library)?;
        Ok(KeyDestination {
            name: ticket.device_name.clone(),
            ticket,
        })
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = code;
        Err(AssistantError::CredentialStore)
    }
}

pub(crate) async fn send(
    owner: &Runtime,
    destination: KeyDestination,
    device_name: String,
    stop: CancelToken,
) -> Result<(), AssistantError> {
    #[cfg(not(target_family = "wasm"))]
    {
        let authority = owner.assistant_admin_authority().await?;
        owner
            .run_assistant_task(async move {
                let key = credential::load()
                    .await?
                    .ok_or(AssistantError::InvalidKey)?;
                if stop.is_canceled() || !authority() {
                    return Err(AssistantError::Library);
                }
                let stop_before_send = stop.clone();
                let (cancel, watch) = relay_cancellation(stop, authority.clone());
                let result = send_key(
                    TransportMode::Network,
                    &destination.ticket,
                    &device_name,
                    &key,
                    Duration::from_secs(15),
                    cancel,
                    move || authority() && !stop_before_send.is_canceled(),
                )
                .await;
                watch.abort();
                result.map_err(|_| AssistantError::Library)
            })
            .await
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = (owner, destination, device_name, stop);
        Err(AssistantError::CredentialStore)
    }
}

#[cfg(not(target_family = "wasm"))]
fn relay_cancellation(
    stop: CancelToken,
    authority: impl Fn() -> bool + Send + 'static,
) -> (SyncCancel, tokio::task::JoinHandle<()>) {
    let cancel = SyncCancel::new();
    let signal = cancel.clone();
    let watcher = tokio::spawn(async move {
        let mut check = tokio::time::interval(Duration::from_millis(250));
        while authority() {
            tokio::select! {
                () = stop.canceled() => break,
                _ = check.tick() => {}
            }
        }
        signal.cancel();
    });
    (cancel, watcher)
}

pub(crate) struct KeyRequest {
    pub(crate) peer: String,
    pub(crate) answer: oneshot::Sender<bool>,
}

pub(crate) async fn receive(
    owner: &Runtime,
    device_name: String,
    stop: CancelToken,
    qr: oneshot::Sender<String>,
    approval: oneshot::Sender<KeyRequest>,
) -> Result<bool, AssistantError> {
    #[cfg(not(target_family = "wasm"))]
    {
        let authority = owner.assistant_admin_authority().await?;
        owner
            .run_assistant_task(async move {
                let receiver = tokio::select! {
                    biased;
                    () = stop.canceled() => return Ok(false),
                    receiver = KeyReceiver::start(TransportMode::Network, &device_name) => receiver,
                }
                .map_err(|_| AssistantError::Library)?;

                let code = Zeroizing::new(receiver.ticket().encode());
                let svg =
                    iptv_sync::qr::encode_qr_svg(&code).map_err(|_| AssistantError::Library)?;
                if qr.send(svg).is_err() {
                    return Ok(false);
                }

                let (cancel, watch) = relay_cancellation(stop.clone(), authority.clone());
                let commit_stop = stop.clone();
                let transfer = receiver
                    .receive(
                        Duration::from_secs(90),
                        cancel,
                        move |peer| async move {
                            let (answer, received) = oneshot::channel();
                            approval.send(KeyRequest { peer, answer }).is_ok()
                                && received.await.unwrap_or(false)
                        },
                        move |key| async move {
                            credential::save(key, move || !commit_stop.is_canceled() && authority())
                                .await
                                .is_ok()
                        },
                    )
                    .await;
                watch.abort();
                match transfer {
                    Ok(()) => Ok(true),
                    Err(_) if stop.is_canceled() => Ok(false),
                    Err(_) => Err(AssistantError::Library),
                }
            })
            .await
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = (owner, device_name, stop, qr, approval);
        Err(AssistantError::CredentialStore)
    }
}

pub(crate) async fn voice_available() -> bool {
    #[cfg(not(target_family = "wasm"))]
    return nsh_extra::speech::available().await;
    #[cfg(target_family = "wasm")]
    false
}

pub(crate) enum SpeechFailure {
    #[cfg_attr(target_family = "wasm", expect(dead_code))]
    PermissionDenied,
    #[cfg_attr(target_family = "wasm", expect(dead_code))]
    NoSpeech,
    Unavailable,
}

pub(crate) async fn listen() -> Result<Zeroizing<String>, SpeechFailure> {
    #[cfg(not(target_family = "wasm"))]
    {
        use nsh_extra::speech::{SpeechError, SpeechEvent, SpeechRequest, recognize};
        let mut request = SpeechRequest::default();
        request.interim = false;
        let mut recognition = recognize(request);
        let mut final_text = None;
        while let Some(event) = recognition.next().await {
            match event {
                SpeechEvent::Result {
                    text,
                    is_final: true,
                } => final_text = Some(Zeroizing::new(text)),
                SpeechEvent::End { error: Some(error) } => {
                    return Err(match error {
                        SpeechError::NotAllowed => SpeechFailure::PermissionDenied,
                        SpeechError::NoSpeech => SpeechFailure::NoSpeech,
                        _ => SpeechFailure::Unavailable,
                    });
                }
                SpeechEvent::End { error: None } => break,
                _ => {}
            }
        }
        final_text
            .filter(|text| !text.trim().is_empty())
            .ok_or(SpeechFailure::NoSpeech)
    }
    #[cfg(target_family = "wasm")]
    Err(SpeechFailure::Unavailable)
}
