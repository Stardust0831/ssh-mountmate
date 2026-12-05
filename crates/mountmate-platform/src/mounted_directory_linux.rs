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
    Connection, Proxy,
    proxy::{Builder, CacheProperties},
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
    let request_path = format!(
        "{DESKTOP}/request/{}/{}",
        sender.trim_start_matches(':').replace('.', "_"),
        token
    );
    // The portal can emit Response before OpenFile returns its request handle.
    // Subscribe to our predicted path first, and accept only the portal sender.
    let request = Builder::<Proxy<'_>>::new(&bus)
        .destination(SERVICE)
        .map_err(io::Error::other)?
        .path(request_path.as_str())
        .map_err(io::Error::other)?
        .interface(REQUEST)
        .map_err(io::Error::other)?
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(io::Error::other)?;
    let outcome = wait(active, deadline, async {
        let mut signals = request
            .receive_signal("Response")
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
        let handle: OwnedObjectPath = reply.body().deserialize().map_err(io::Error::other)?;
        if handle.as_str() != request_path {
            return Err(io::Error::other(
                "desktop portal returned a different request",
            ));
        }
        let response = signals
            .next()
            .await
            .ok_or_else(|| io::Error::other("desktop portal disconnected"))?;
        let (code, _): (u32, HashMap<String, OwnedValue>) =
            response.body().deserialize().map_err(io::Error::other)?;
        Ok(code)
    })
    .await;
    match outcome {
        Ok(0) if active.load(Ordering::Acquire) => Ok(()),
        Ok(0 | 1) => Err(io::ErrorKind::Interrupted.into()),
        Ok(_) => Err(io::Error::other(
            "desktop portal could not open the directory",
        )),
        Err(error) => {
            let _ = timeout(Duration::from_secs(1), request.call_noreply("Close", &())).await;
            Err(error)
        }
    }
}
