//! Mark the municipal frame threads as Games work with the Windows multimedia scheduler.
use std::cell::OnceCell;
use windows_sys::Win32::{
    Foundation::HANDLE,
    System::Threading::{AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW},
};

pub(super) struct Registration(HANDLE);
impl Registration {
    pub fn current() -> Self {
        let mut task_index = 0;
        // The OS owns the returned handle. Only its registering thread may revert it.
        let handle =
            unsafe { AvSetMmThreadCharacteristicsW(windows_sys::w!("Games"), &mut task_index) };
        Self(handle)
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                AvRevertMmThreadCharacteristics(self.0);
            }
        }
    }
}

pub(super) fn register_worker() {
    thread_local! { static TASK: OnceCell<Registration> = const { OnceCell::new() }; }
    TASK.with(|task| {
        task.get_or_init(Registration::current);
    });
}

pub(super) fn register_render_thread(_: &mut bevy::prelude::World) {
    register_worker();
}
