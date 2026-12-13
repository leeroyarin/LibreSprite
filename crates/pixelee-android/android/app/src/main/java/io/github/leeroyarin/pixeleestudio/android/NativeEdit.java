// SPDX-License-Identifier: GPL-2.0-only
package io.github.leeroyarin.pixeleestudio.android;

final class NativeEdit {
    static { System.loadLibrary("pixelee_android"); }

    private NativeEdit() {}
    static native int[] blank();
    static native int[] open(String extension, byte[] bytes);
    static native void touch(int phase, int x, int y, int color);
    static native int[] patch();
    static native void history(boolean redo);
    static native boolean dirty();
    static native byte[] encode();
    static native void markSaved();
}
