//! Android Keystore calls for the assistant, including on Leanback hosts.

use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JClass},
};
use std::sync::OnceLock;

static HOST: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

// SAFETY: the matching static JNI declaration supplies this class's JNI handles.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_hantekllc_iptvrs_host_AssistantCredentials_initialize(
    env: JNIEnv<'_>,
    class: JClass<'_>,
) {
    if let (Ok(vm), Ok(class)) = (env.get_java_vm(), env.new_global_ref(class)) {
        let _ = HOST.set((vm, class));
    }
}

#[cfg(not(feature = "test-support"))]
pub(super) fn call<T>(
    operation: impl FnOnce(&mut JNIEnv<'_>, &JClass<'_>) -> jni::errors::Result<T>,
) -> Option<T> {
    let (vm, class) = HOST.get()?;
    let mut env = vm.attach_current_thread().ok()?;
    let class: &JClass = class.as_obj().into();
    let result = env.with_local_frame(4, |env| operation(env, class));
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    result.ok()
}
