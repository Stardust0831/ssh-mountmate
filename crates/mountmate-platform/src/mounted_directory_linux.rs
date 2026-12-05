use std::{
    collections::HashMap,
    future::Future,
    io,
    os::fd::AsFd,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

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
    active: &AtomicBool,
    deadline: Instant,
    action: impl Future<Output = io::Result<T>>,
) -> io::Result<T> {
    let cancelled = async {
        while active.load(Ordering::Acquire) {
            sleep(Duration::from_millis(75)).await;
        }
    };
    tokio::select! {
        biased;
        () = cancelled => Err(io::ErrorKind::Interrupted.into()),
        () = sleep_until(deadline) => Err(io::ErrorKind::TimedOut.into()),
        result = action => result,
    }
}

pub(super) fn open_folder(directory: &MountedDirectory, active: &AtomicBool) -> io::Result<()> {
    // The caller holds the observed mount on a blocking worker.
    tokio::runtime::Handle::try_current()
        .map_err(io::Error::other)?
        .block_on(open(
            directory,
            active,
            Instant::now() + Duration::from_secs(30),
        ))
}

async fn open(
    directory: &MountedDirectory,
    active: &AtomicBool,
    deadline: Instant,
) -> io::Result<()> {
    let bus = wait(active, deadline, async {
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
    let outcome = wait(active, deadline, async {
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
        if !active.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let options = HashMap::from([("handle_token", Value::from(token.as_str()))]);
        let reply = bus
            .call_method(
                Some(SERVICE),
                DESKTOP,
                Some("org.freedesktop.portal.OpenURI"),
                "OpenFile",
                &("", Fd::from(directory.file().as_fd()), options),
            )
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
        Ok(0) if active.load(Ordering::Acquire) => Ok(()),
        Ok(0 | 1) => Err(io::ErrorKind::Interrupted.into()),
        Ok(_) => Err(io::Error::other(
            "desktop portal could not open the directory",
        )),
        Err(error) => {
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
    }
}
