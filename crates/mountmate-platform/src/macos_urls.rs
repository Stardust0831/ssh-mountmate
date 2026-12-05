//! Receive Launch Services URLs without replacing the window system's app delegate.
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::NSApplicationWillFinishLaunchingNotification;
use objc2_foundation::{
    MainThreadMarker, NSAppleEventDescriptor, NSAppleEventManager, NSNotification,
    NSNotificationCenter, NSObject,
};

use crate::PlatformError;

const GET_URL: u32 = u32::from_be_bytes(*b"GURL");
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
type UrlCallback = Box<dyn Fn(&str)>;

define_class!(
    // SAFETY: NSObject has no subclassing requirements. Both callbacks are
    // registered for AppKit's main-thread launch and URL events.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = UrlCallback]
    struct SSHMountMateUrlObserver;

    impl SSHMountMateUrlObserver {
        #[unsafe(method(mountMateWillLaunch:))]
        fn will_launch(&self, _note: &NSNotification) {
            // SAFETY: The selector below implements Apple's two-descriptor
            // callback. Event class and ID are the standard kAEGetURL FourCCs.
            unsafe {
                let _: () = msg_send![
                    &*NSAppleEventManager::sharedAppleEventManager(),
                    setEventHandler: self,
                    andSelector: sel!(mountMateHandleUrl:withReplyEvent:),
                    forEventClass: GET_URL,
                    andEventID: GET_URL,
                ];
            }
        }

        #[unsafe(method(mountMateHandleUrl:withReplyEvent:))]
        fn handle_url(&self, event: &NSAppleEventDescriptor, _reply: Option<&NSAppleEventDescriptor>) {
            // SAFETY: paramDescriptorForKeyword: takes an AEKeyword (u32)
            // and returns an optional NSAppleEventDescriptor.
            let direct: Option<Retained<NSAppleEventDescriptor>> =
                unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
            if let Some(raw) = direct.and_then(|d| d.stringValue()) {
                (self.ivars())(&raw.to_string());
            }
        }
    }
);

struct UrlEvents(Retained<SSHMountMateUrlObserver>);

impl Drop for UrlEvents {
    fn drop(&mut self) {
        // SAFETY: This is the live observer and the same registered event pair.
        unsafe {
            NSNotificationCenter::defaultCenter().removeObserver(&self.0);
            let _: () = msg_send![
                &*NSAppleEventManager::sharedAppleEventManager(),
                removeEventHandlerForEventClass: GET_URL,
                andEventID: GET_URL,
            ];
        }
    }
}

/// Install before starting the GUI and retain the result for the event loop's lifetime.
pub fn install_url_handler(callback: impl Fn(&str) + 'static) -> Result<impl Drop, PlatformError> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| PlatformError::Failed("URL events require the main thread".into()))?;
    let observer = SSHMountMateUrlObserver::alloc(mtm).set_ivars(Box::new(callback));
    // SAFETY: NSObject's init returns the initialized subclass. The launch
    // selector takes one notification, and UrlEvents keeps its target alive.
    unsafe {
        let observer: Retained<SSHMountMateUrlObserver> = msg_send![super(observer), init];
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &observer,
            sel!(mountMateWillLaunch:),
            Some(NSApplicationWillFinishLaunchingNotification),
            None,
        );
        Ok(UrlEvents(observer))
    }
}
