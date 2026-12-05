use std::{collections::HashMap, future::Future, io, os::fd::AsFd, time::Duration};

use super::DirectoryDispatch;
use futures_lite::StreamExt;
use mountmate_core::mounted_directory::MountedDirectory;
use tokio::time::{Instant, sleep, sleep_until, timeout};
use uuid::Uuid;
use zbus::{
    Connection, MatchRule, MessageStream,
    message::Type,
    zvariant::{Fd, OwnedObjectPath, OwnedValue, Value},
};

const SERVICE: &str = "org.freedesktop.portal.Desktop";
const DESKTOP: &str = "/org/freedesktop/portal/desktop";
const REQUEST: &str = "org.freedesktop.portal.Request";

async fn wait<T>(
    dispatch: &DirectoryDispatch,
    deadline: Instant,
    action: impl Future<Output = io::Result<T>>,
) -> io::Result<T> {
    let cancelled = async {
        while !dispatch.is_cancelled() {
            sleep(Duration::from_millis(75)).await;
        }
    };
    tokio::select! {
        biased;
        // A terminal response already delivered by the desktop determines whether
        // it is safe to roll back the mount, even when cancellation is also ready.
        result = action => result,
        () = cancelled => Err(io::ErrorKind::Interrupted.into()),
        () = sleep_until(deadline) => Err(io::ErrorKind::TimedOut.into()),
    }
}

pub(super) fn open_folder(
    directory: &MountedDirectory,
    dispatch: &DirectoryDispatch,
) -> io::Result<()> {
    // The caller holds the observed mount on a blocking worker.
    tokio::runtime::Handle::try_current()
        .map_err(io::Error::other)?
        .block_on(open(
            directory,
            dispatch,
            Instant::now() + Duration::from_secs(30),
        ))
}

async fn open(
    directory: &MountedDirectory,
    dispatch: &DirectoryDispatch,
    deadline: Instant,
) -> io::Result<()> {
    let bus = wait(dispatch, deadline, async {
        Connection::session().await.map_err(io::Error::other)
    })
    .await?;
    let sender = bus
        .unique_name()
        .ok_or_else(|| io::Error::other("session bus has no sender"))?;
    let token = Uuid::new_v4().simple().to_string();
    let mut handle = OwnedObjectPath::try_from(format!(
        "{DESKTOP}/request/{}/{}",
        sender.trim_start_matches(':').replace('.', "_"),
        token
    ))
    .map_err(io::Error::other)?;
    let mut recipient = SERVICE.to_owned();
    let mut sent = false;
    let outcome = wait(dispatch, deadline, async {
        // Subscribe before OpenFile to retain early signals, including on an
        // older portal's chosen handle. Bind each response to the method reply.
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(SERVICE)
            .and_then(|r| r.interface(REQUEST))
            .and_then(|r| r.member("Response"))
            .map_err(io::Error::other)?
            .build();
        let mut signals = MessageStream::for_match_rule(rule, &bus, None)
            .await
            .map_err(io::Error::other)?;
        let options = HashMap::from([("handle_token", Value::from(token.as_str()))]);
        let body = ("", Fd::from(directory.file().as_fd()), options);
        let reply = dispatch
            .dispatch(|| {
                sent = true;
                bus.call_method(
                    Some(SERVICE),
                    DESKTOP,
                    Some("org.freedesktop.portal.OpenURI"),
                    "OpenFile",
                    &body,
                )
            })?
            .await
            .map_err(io::Error::other)?;
        let header = reply.header();
        let responder = header
            .sender()
            .ok_or_else(|| io::Error::other("desktop portal reply has no sender"))?;
        recipient = responder.as_str().to_owned();
        handle = reply.body().deserialize().map_err(io::Error::other)?;
        while let Some(signal) = signals.next().await {
            let signal = signal.map_err(io::Error::other)?;
            let header = signal.header();
            if header.sender() == Some(responder) && header.path() == Some(&*handle) {
                let (code, _): (u32, HashMap<String, OwnedValue>) =
                    signal.body().deserialize().map_err(io::Error::other)?;
                return Ok(code);
            }
        }
        Err(io::Error::other("desktop portal disconnected"))
    })
    .await;
    match outcome {
        Ok(0) => Ok(()),
        Ok(1) => Err(io::ErrorKind::Interrupted.into()),
        Ok(_) => Err(io::Error::other(
            "desktop portal could not open the directory",
        )),
        Err(error) if sent => {
            let _ = timeout(
                Duration::from_secs(1),
                bus.call_method(
                    Some(recipient.as_str()),
                    handle.as_str(),
                    Some(REQUEST),
                    "Close",
                    &(),
                ),
            )
            .await;
            Err(error)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn a_delivered_portal_result_survives_late_cancellation() {
        let request = DirectoryDispatch::default();
        request.dispatch(|| ()).unwrap();
        request.cancel();
        let deadline = Instant::now() + Duration::from_secs(1);
        let delivered = wait(&request, deadline, std::future::ready(Ok(0_u32))).await;
        assert_eq!(delivered.unwrap(), 0);
        let pending = wait(
            &request,
            deadline,
            std::future::pending::<io::Result<u32>>(),
        )
        .await;
        assert_eq!(pending.unwrap_err().kind(), io::ErrorKind::Interrupted);
    }
}
