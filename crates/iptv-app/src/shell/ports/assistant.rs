//! Explicit Settings commands for the Sports authoring assistant.

use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::future::{Either, select};
use iptv_core::capabilities::FormFactor;
use iptv_import::CancelToken;
use iptv_runtime::{Runtime, assistant::AssistantError};
use nsh_base::alert_dialog;
use nsh_core::{element::DialogCloser, prelude::*};

use crate::host::{assistant, qr_scan};
use crate::kit::{
    i18n::{tr, trf},
    toast::notify,
};

use crate::stores::assistant::AssistantPanel;

struct CancelTransfer(CancelToken);

impl Drop for CancelTransfer {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

pub(crate) fn open(panel: AssistantPanel, owner: Rc<Runtime>) {
    let tv = crate::wiring::device::current().form_factor() == FormFactor::Tv;
    drop(spawn(async move {
        if let Err(error) = settings(panel, owner, tv).await {
            notify(error_text(error));
        }
    }));
}

async fn settings(
    panel: AssistantPanel,
    owner: Rc<Runtime>,
    tv: bool,
) -> Result<(), AssistantError> {
    let (has_key, unreadable) = match assistant::has_key(&owner).await {
        Ok(has_key) => (has_key, false),
        Err(AssistantError::InvalidKey | AssistantError::CredentialStore) => (false, true),
        Err(error) => return Err(error),
    };
    let mut options = alert_dialog()
        .title(tr("Matching assistant"))
        .action_sheet();
    if tv {
        options = options.action("receive", tr("Receive API key"));
        if has_key {
            options = options.action("speak", tr("Speak a request"));
        }
    } else {
        options = options.action("paste", tr("Paste API key"));
        if has_key {
            options = options.action("send", tr("Send API key to TV"));
            options = options.action("request", tr("Paste matching request"));
        }
    }
    if has_key || unreadable {
        options = options.destructive("remove", tr("Remove API key"));
    }
    let choice = options.cancel("cancel", tr("Cancel")).show().await;
    match choice.ok().and_then(|choice| choice.action).as_deref() {
        Some("paste") => {
            assistant::paste_key(&owner).await?;
            notify(tr("API key saved"));
        }
        Some("remove") => {
            if confirm(
                tr("Remove API key"),
                tr("The assistant will stop working on this device."),
                tr("Remove API key"),
            )
            .await
            {
                assistant::remove_key(&owner).await?;
                notify(tr("API key removed"));
            }
        }
        Some("send") => send_key(&owner).await?,
        Some("receive") => receive_key(panel, owner),
        Some("speak") => speak(&owner).await?,
        Some("request") => {
            let request = zeroize::Zeroizing::new(clipboard_text().await);
            propose(&owner, request).await?;
        }
        _ => {}
    }
    Ok(())
}

async fn send_key(owner: &Runtime) -> Result<(), AssistantError> {
    let mut dialog = alert_dialog()
        .title(tr("Send API key to TV"))
        .action("paste", tr("Paste TV code"));
    if qr_scan::photo_available().await {
        dialog = dialog.action("scan", tr("Scan TV code"));
    }
    let answer = dialog.cancel("cancel", tr("Cancel")).show().await;
    let code = match answer.ok().and_then(|answer| answer.action).as_deref() {
        Some("scan") => match qr_scan::take_photo().await {
            qr_scan::PhotoScan::Code(code) => code,
            qr_scan::PhotoScan::Canceled => return Ok(()),
            _ => return Err(AssistantError::Library),
        },
        Some("paste") => clipboard_text().await,
        _ => return Ok(()),
    };
    let destination = assistant::key_destination(code)?;
    let question = trf(
        "Send your OpenAI API key to {device}?",
        &[("device", (&destination.name).into())],
    );
    if !confirm(tr("Send API key to TV"), &question, tr("Send")).await {
        return Ok(());
    }
    let device_name = pairing_name(tr("Patina device"));
    let cancel = CancelTransfer(CancelToken::new());
    let waiting = alert_dialog()
        .title(tr("Waiting for TV approval"))
        .close_on_escape(true)
        .cancel("cancel", tr("Cancel"))
        .show();
    let closer = waiting.closer();
    match select(
        Box::pin(assistant::send(
            owner,
            destination,
            device_name,
            cancel.0.clone(),
        )),
        Box::pin(waiting),
    )
    .await
    {
        Either::Left((result, _)) => {
            if let Some(closer) = closer {
                closer.close();
            }
            result?;
            notify(tr("API key sent"));
        }
        Either::Right(_) => {}
    }
    Ok(())
}

fn pairing_name(fallback: &str) -> String {
    crate::wiring::device::name()
        .or_else(crate::host::device_name)
        .unwrap_or_else(|| fallback.to_owned())
}

fn receive_key(panel: AssistantPanel, owner: Rc<Runtime>) {
    let device_name = pairing_name(tr("Patina TV"));
    let stop = panel.prepare();
    let cancel = CancelTransfer(stop.clone());
    let (qr, qr_ready) = oneshot::channel();
    let (request, request_ready) = oneshot::channel();
    drop(spawn(async move {
        let _cancel = cancel;
        let transfer = assistant::receive(&owner, device_name, stop.clone(), qr, request);
        let dialog = async {
            let Ok(qr) = qr_ready.await else {
                return;
            };
            if stop.is_canceled() {
                return;
            }
            panel.show_code(qr);
            let Ok(request) = request_ready.await else {
                return;
            };
            if stop.is_canceled() {
                return;
            }
            panel.request_approval();
            let question = trf(
                "Save the API key from {device} on this TV?",
                &[("device", (&request.peer).into())],
            );
            let approved = confirm(tr("Receive API key"), &question, tr("Save API key")).await;
            let _ = request.answer.send(approved && !stop.is_canceled());
        };
        let result = match select(Box::pin(transfer), Box::pin(dialog)).await {
            Either::Left((result, _)) => result,
            Either::Right(((), transfer)) => transfer.await,
        };
        let canceled = stop.is_canceled();
        if !canceled {
            panel.close();
        }
        // A key that reached secure storage has a result even if Back closed the panel.
        match result {
            Ok(true) => notify(tr("API key saved")),
            Err(error) if !canceled => notify(error_text(error)),
            _ => {}
        }
    }));
}

async fn speak(owner: &Runtime) -> Result<(), AssistantError> {
    if !assistant::voice_available().await {
        notify(tr("Voice input is unavailable on this TV"));
        return Ok(());
    }
    if !confirm(
        tr("Speak a request"),
        tr("Voice requests use your TV’s speech service, which may process audio online."),
        tr("Start listening"),
    )
    .await
    {
        return Ok(());
    }
    let listening = alert_dialog()
        .title(tr("Listening"))
        .description(tr("Describe a Sports matching rule you want to improve."))
        .close_on_escape(true)
        .cancel("cancel", tr("Cancel"))
        .show();
    let closer = listening.closer();
    let spoken = match select(Box::pin(assistant::listen()), Box::pin(listening)).await {
        Either::Left((spoken, _)) => {
            if let Some(closer) = closer {
                closer.close();
            }
            spoken
        }
        Either::Right(_) => return Ok(()),
    };
    match spoken {
        Ok(spoken) => return propose(owner, spoken).await,
        Err(assistant::SpeechFailure::PermissionDenied) => {
            notify(tr("Allow microphone access to speak a request"));
        }
        Err(assistant::SpeechFailure::NoSpeech) => notify(tr("No speech was captured")),
        Err(assistant::SpeechFailure::Unavailable) => {
            notify(tr("Voice input is unavailable on this TV"));
        }
    }
    Ok(())
}

async fn propose(
    owner: &Runtime,
    request: zeroize::Zeroizing<String>,
) -> Result<(), AssistantError> {
    let now = unix_now()?;
    let reviewed = owner.assistant_inspection(request, now).await?;
    let question = trf(
        "Send this request and redacted Sports samples to OpenAI? {request}",
        &[("request", reviewed.prompt().into())],
    );
    if !confirm(tr("Send matching request"), &question, tr("Send")).await {
        return Ok(());
    }
    let request = zeroize::Zeroizing::new(reviewed.prompt().to_owned());
    let fresh = owner.assistant_inspection(request, unix_now()?).await?;
    let proposals = assistant::propose(owner, fresh).await?;
    notify(&trf(
        "Rules proposed: {count}",
        &[("count", proposals.rules.len().into())],
    ));
    Ok(())
}

struct DismissDialog(Option<DialogCloser>);

impl Drop for DismissDialog {
    fn drop(&mut self) {
        if let Some(closer) = self.0.take() {
            closer.close();
        }
    }
}

fn unix_now() -> Result<i64, AssistantError> {
    crate::host::since_epoch()
        .and_then(|now| i64::try_from(now.as_secs()).ok())
        .ok_or(AssistantError::Library)
}

async fn confirm(title: &str, description: &str, action: &str) -> bool {
    let answer = alert_dialog()
        .title(title.to_owned())
        .description(description.to_owned())
        .action("yes", action.to_owned())
        .cancel("no", tr("Cancel"))
        .close_on_escape(true)
        .show();
    let _close = DismissDialog(answer.closer());
    answer
        .await
        .is_ok_and(|answer| answer.action.as_deref() == Some("yes"))
}

fn error_text(error: AssistantError) -> &'static str {
    match error {
        AssistantError::InvalidKey => tr("Enter a valid model API key"),
        AssistantError::CredentialStore => tr("Secure credential storage is unavailable"),
        AssistantError::Library => tr("The assistant could not complete this action"),
        AssistantError::Locked => tr("This library has parental restrictions"),
        AssistantError::Redacted => tr("The request could not be redacted"),
        AssistantError::ModelUnavailable => tr("The model request failed"),
        AssistantError::InvalidProfile => tr("The proposed rules are invalid"),
    }
}
