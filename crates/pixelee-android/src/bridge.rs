// SPDX-License-Identifier: GPL-2.0-only

use super::{Surface, Touch};
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass, JString},
    sys::{jboolean, jbyteArray, jint, jintArray},
};
use std::{cell::RefCell, ptr::null_mut};

thread_local! {
    static EDITOR: RefCell<Option<Surface>> = const { RefCell::new(None) };
}

type BridgeResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn with_editor<T>(action: impl FnOnce(&mut Surface) -> BridgeResult<T>) -> BridgeResult<T> {
    EDITOR.with_borrow_mut(|editor| {
        action(
            editor
                .as_mut()
                .ok_or("The Android editor has not been initialized")?,
        )
    })
}

fn result_or_throw<T>(env: &mut JNIEnv<'_>, result: BridgeResult<T>, fallback: T) -> T {
    match result {
        Ok(value) => value,
        Err(error) => {
            let _ = env.throw_new("java/lang/IllegalStateException", error.to_string());
            fallback
        }
    }
}

fn integers(env: &JNIEnv<'_>, values: &[i32]) -> BridgeResult<jintArray> {
    let array = env.new_int_array(i32::try_from(values.len())?)?;
    env.set_int_array_region(&array, 0, values)?;
    Ok(array.into_raw())
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_leeroyarin_pixeleestudio_android_NativeEdit_blank(
    mut env: JNIEnv,
    _: JClass,
) -> jintArray {
    let result = (|| {
        let editor = Surface::blank()?;
        let result = integers(&env, &editor.size())?;
        EDITOR.set(Some(editor));
        Ok(result)
    })();
    result_or_throw(&mut env, result, null_mut())
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_leeroyarin_pixeleestudio_android_NativeEdit_open(
    mut env: JNIEnv,
    _: JClass,
    extension: JString,
    bytes: JByteArray,
) -> jintArray {
    let result = (|| {
        let extension: String = env.get_string(&extension)?.into();
        let editor = Surface::open(&extension, env.convert_byte_array(bytes)?)?;
        let result = integers(&env, &editor.size())?;
        EDITOR.set(Some(editor));
        Ok(result)
    })();
    result_or_throw(&mut env, result, null_mut())
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_leeroyarin_pixeleestudio_android_NativeEdit_touch(
    mut env: JNIEnv,
    _: JClass,
    phase: jint,
    x: jint,
    y: jint,
    rgb: jint,
) {
    let result = with_editor(|editor| {
        let phase = match phase {
            0 => Touch::Press,
            1 => Touch::Move,
            2 => Touch::Release,
            3 => Touch::Cancel,
            _ => return Err("Unrecognized touch phase".into()),
        };
        editor.touch(phase, (u16::try_from(x)?, u16::try_from(y)?), rgb as u32)?;
        Ok(())
    });
    result_or_throw(&mut env, result, ());
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_leeroyarin_pixeleestudio_android_NativeEdit_patch(
    mut env: JNIEnv,
    _: JClass,
) -> jintArray {
    let result = with_editor(|editor| match editor.take_patch()? {
        Some(patch) => integers(&env, &patch),
        None => Ok(null_mut()),
    });
    result_or_throw(&mut env, result, null_mut())
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_leeroyarin_pixeleestudio_android_NativeEdit_history(
    mut env: JNIEnv,
    _: JClass,
    redo: jboolean,
) {
    let result = with_editor(|editor| {
        editor.history(redo != 0);
        Ok(())
    });
    result_or_throw(&mut env, result, ());
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_leeroyarin_pixeleestudio_android_NativeEdit_dirty(
    mut env: JNIEnv,
    _: JClass,
) -> jboolean {
    let result = with_editor(|editor| Ok(editor.dirty() as jboolean));
    result_or_throw(&mut env, result, 0)
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_leeroyarin_pixeleestudio_android_NativeEdit_encode(
    mut env: JNIEnv,
    _: JClass,
) -> jbyteArray {
    let result =
        with_editor(|editor| Ok(env.byte_array_from_slice(&editor.encode_ase()?)?.into_raw()));
    result_or_throw(&mut env, result, null_mut())
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_leeroyarin_pixeleestudio_android_NativeEdit_markSaved(
    mut env: JNIEnv,
    _: JClass,
) {
    let result = with_editor(|editor| {
        editor.mark_saved();
        Ok(())
    });
    result_or_throw(&mut env, result, ());
}
