#[cfg(target_os = "macos")]
use super::{ConversationSummary, HashMap, Preferences};

#[cfg(target_os = "macos")]
#[derive(Default)]
pub(super) struct AgentActivity {
    notifications: bool,
    keep_awake: bool,
    sleep_hold: Option<macos::SleepHold>,
}

#[cfg(target_os = "macos")]
impl AgentActivity {
    pub(super) fn update_preferences(
        &mut self,
        prefs: &Preferences,
        threads: &[ConversationSummary],
    ) {
        if prefs.agent_notifications && !self.notifications {
            macos::authorize_notifications();
        }
        self.notifications = prefs.agent_notifications;
        self.keep_awake = prefs.keep_awake;
        self.update_sleep_hold(threads);
    }

    pub(super) fn update_threads(
        &mut self,
        previous: &[ConversationSummary],
        threads: &[ConversationSummary],
    ) {
        self.update_sleep_hold(threads);
        if !self.notifications || macos::is_frontmost() {
            return;
        }
        let previous: HashMap<_, _> = previous
            .iter()
            .map(|thread| (&thread.id, &thread.completed_run))
            .collect();
        for thread in threads {
            let Some(run) = &thread.completed_run else {
                continue;
            };
            if previous.get(&thread.id).and_then(|run| run.as_ref()) != Some(run) {
                macos::notify_completed(&run.0, &thread.name);
            }
        }
    }

    fn update_sleep_hold(&mut self, threads: &[ConversationSummary]) {
        use huggler::RunStatus;
        let wanted = self.keep_awake
            && threads.iter().any(|thread| {
                thread.active_children
                    || (thread.status == Some(RunStatus::Queued) && !thread.queue_held)
                    || matches!(
                        thread.status,
                        Some(RunStatus::Starting | RunStatus::Running | RunStatus::Waiting)
                    )
            });
        if wanted {
            if self.sleep_hold.is_none() {
                self.sleep_hold = macos::SleepHold::acquire();
            }
        } else {
            self.sleep_hold = None;
        }
    }
}

pub(super) fn native_child_status(status: huggler::NativeChildStatus) -> &'static str {
    use huggler::NativeChildStatus;
    match status {
        NativeChildStatus::Starting => "Starting",
        NativeChildStatus::Running => "Running",
        NativeChildStatus::RequiresAction => "Needs input",
        NativeChildStatus::Idle => "Idle",
        NativeChildStatus::Unknown => "Status unavailable",
        NativeChildStatus::Completed => "Completed",
        NativeChildStatus::Interrupted => "Interrupted",
        NativeChildStatus::Failed => "Failed",
        NativeChildStatus::Disconnected => "Disconnected",
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use block2::RcBlock;
    use core_foundation::{
        base::TCFType,
        string::{CFString, CFStringRef},
    };
    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::{NSBundle, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent,
        UNNotificationRequest, UNNotificationSettings, UNUserNotificationCenter,
    };
    use std::ptr::NonNull;

    pub(super) fn is_frontmost() -> bool {
        NSRunningApplication::currentApplication().isActive()
    }

    fn can_use_notification_center() -> bool {
        #[cfg(feature = "qualification")]
        if crate::qualification::scripted()
            && !crate::qualification::checks_background_notifications()
        {
            // Keep system permission dialogs out of regular scripted checks.
            return false;
        }
        // Notification Center requires an application bundle.
        NSBundle::mainBundle().bundleIdentifier().is_some()
    }

    pub(super) fn authorize_notifications() {
        if can_use_notification_center() {
            UNUserNotificationCenter::currentNotificationCenter()
                .requestAuthorizationWithOptions_completionHandler(
                    UNAuthorizationOptions::Alert,
                    &RcBlock::new(|_, _| {}),
                );
        }
    }

    pub(super) fn notify_completed(run: &str, name: &str) {
        if !can_use_notification_center() {
            return;
        }
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str("Conversation completed"));
        content.setBody(&NSString::from_str(name));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(run),
            &content,
            None,
        );
        center.getNotificationSettingsWithCompletionHandler(&RcBlock::new(
            move |settings: NonNull<UNNotificationSettings>| {
                // The settings object is valid for the duration of this callback.
                let settings = unsafe { settings.as_ref() };
                let can_schedule = matches!(
                    settings.authorizationStatus(),
                    UNAuthorizationStatus::Authorized | UNAuthorizationStatus::Provisional
                );
                if can_schedule {
                    UNUserNotificationCenter::currentNotificationCenter()
                        .addNotificationRequest_withCompletionHandler(&request, None);
                }
            },
        ));
    }

    const ASSERTION_LEVEL_ON: u32 = 255;

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(
            assertion_type: CFStringRef,
            level: u32,
            name: CFStringRef,
            assertion_id: *mut u32,
        ) -> i32;
        fn IOPMAssertionRelease(assertion_id: u32) -> i32;
    }

    pub(super) struct SleepHold(u32);

    impl SleepHold {
        pub(super) fn acquire() -> Option<Self> {
            let assertion_type = CFString::new("PreventUserIdleSystemSleep");
            let name = CFString::new("Bear agents are running");
            let mut id = 0;
            // The strings and writable ID stay alive for the call.
            let result = unsafe {
                IOPMAssertionCreateWithName(
                    assertion_type.as_concrete_TypeRef(),
                    ASSERTION_LEVEL_ON,
                    name.as_concrete_TypeRef(),
                    &mut id,
                )
            };
            if result != 0 {
                eprintln!("Could not prevent idle system sleep: {result:#x}");
                return None;
            }
            Some(Self(id))
        }
    }

    impl Drop for SleepHold {
        fn drop(&mut self) {
            // The process owns this assertion ID until release.
            unsafe { IOPMAssertionRelease(self.0) };
        }
    }
}
