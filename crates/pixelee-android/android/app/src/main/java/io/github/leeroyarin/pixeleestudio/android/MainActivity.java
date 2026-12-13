// SPDX-License-Identifier: GPL-2.0-only
package io.github.leeroyarin.pixeleestudio.android;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapShader;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Shader;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.Locale;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

public final class MainActivity extends Activity {
    private static final int OPEN = 1;
    private static final int SAVE = 2;
    private static final int MAX_INPUT = 128 * 1024 * 1024;
    private final ExecutorService io = Executors.newSingleThreadExecutor();
    private EditorView editor;
    private TextView filename;
    private Button open;
    private Button save;
    private Button undo;
    private Button redo;
    private String name = "Untitled";
    private boolean busy;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(0xff15201c);
        root.setOnApplyWindowInsetsListener((view, insets) -> {
            if (Build.VERSION.SDK_INT >= 30) {
                var bars = insets.getInsets(WindowInsets.Type.systemBars());
                view.setPadding(bars.left, bars.top, bars.right, bars.bottom);
            } else {
                view.setPadding(insets.getSystemWindowInsetLeft(), insets.getSystemWindowInsetTop(),
                    insets.getSystemWindowInsetRight(), insets.getSystemWindowInsetBottom());
            }
            return insets;
        });

        LinearLayout toolbar = new LinearLayout(this);
        open = button(toolbar, "Open", "Open a sprite", this::confirmOpen);
        save = button(toolbar, "Save ASE", "Save an editable ASE image", this::chooseDestination);
        undo = button(toolbar, "↶", "Undo", () -> editHistory(false));
        redo = button(toolbar, "↷", "Redo", () -> editHistory(true));
        root.addView(toolbar);
        filename = new TextView(this);
        filename.setPadding(dp(12), dp(4), dp(12), dp(4));
        filename.setTextColor(0xffb1c6bb);
        root.addView(filename);
        editor = new EditorView();
        root.addView(editor, new LinearLayout.LayoutParams(-1, 0, 1));
        setContentView(root);
        showDocument(NativeEdit.blank(), name);
    }

    private Button button(LinearLayout toolbar, String label, String description, Runnable action) {
        Button button = new Button(this);
        button.setText(label);
        button.setContentDescription(description);
        if (Build.VERSION.SDK_INT >= 26) button.setTooltipText(description);
        button.setAllCaps(false);
        button.setOnClickListener(v -> action.run());
        toolbar.addView(button, new LinearLayout.LayoutParams(0, -2, 1));
        return button;
    }

    private int dp(float value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    private void showDocument(int[] size, String documentName) {
        name = documentName;
        filename.setText(name + "  ·  " + size[0] + " × " + size[1]);
        editor.reset(size[0], size[1]);
    }

    private void setBusy(boolean value) {
        busy = value;
        for (Button control : new Button[]{open, save, undo, redo}) control.setEnabled(!value);
    }

    private void confirmOpen() {
        if (!NativeEdit.dirty()) {
            chooseSource();
            return;
        }
        new AlertDialog.Builder(this)
            .setMessage("Discard the edits to this sprite?")
            .setNegativeButton("Cancel", null)
            .setPositiveButton("Open another sprite", (dialog, index) -> chooseSource())
            .show();
    }

    private void chooseSource() {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("*/*");
        startActivityForResult(intent, OPEN);
    }

    private void chooseDestination() {
        String title = name.replaceFirst("\\.[^.]+$", "") + ".ase";
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("application/octet-stream")
            .putExtra(Intent.EXTRA_TITLE, title);
        startActivityForResult(intent, SAVE);
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (result != RESULT_OK || data == null || data.getData() == null) return;
        if (request == OPEN) readSprite(data.getData());
        if (request == SAVE) writeSprite(data.getData());
    }

    private void readSprite(Uri uri) {
        setBusy(true);
        io.execute(() -> {
            try {
                String displayName = displayName(uri);
                byte[] bytes;
                try (InputStream input = getContentResolver().openInputStream(uri);
                     ByteArrayOutputStream buffer = new ByteArrayOutputStream()) {
                    if (input == null) throw new IOException("The selected file could not be opened.");
                    byte[] chunk = new byte[32768];
                    for (int n; (n = input.read(chunk)) != -1;) {
                        if (n > MAX_INPUT - buffer.size()) throw new IOException("The sprite exceeds 128 MB.");
                        buffer.write(chunk, 0, n);
                    }
                    bytes = buffer.toByteArray();
                }
                runOnUiThread(() -> {
                    if (isDestroyed()) return;
                    try {
                        int dot = displayName.lastIndexOf('.');
                        String extension = dot < 0 ? "" : displayName.substring(dot + 1).toLowerCase(Locale.ROOT);
                        showDocument(NativeEdit.open(extension, bytes), displayName);
                    } catch (RuntimeException error) {
                        showError(error);
                    } finally {
                        setBusy(false);
                    }
                });
            } catch (Exception error) {
                finishIo(error);
            }
        });
    }

    private void writeSprite(Uri uri) {
        final byte[] bytes;
        try {
            bytes = NativeEdit.encode();
        } catch (RuntimeException error) {
            showError(error);
            return;
        }
        setBusy(true);
        io.execute(() -> {
            try {
                try (OutputStream output = getContentResolver().openOutputStream(uri, "w")) {
                    if (output == null) throw new IOException("The destination could not be opened.");
                    output.write(bytes);
                }
                String savedName = displayName(uri);
                runOnUiThread(() -> {
                    if (isDestroyed()) return;
                    NativeEdit.markSaved();
                    name = savedName;
                    filename.setText(name + "  ·  " + editor.bitmap.getWidth() + " × " + editor.bitmap.getHeight());
                    Toast.makeText(this, "Saved " + name, Toast.LENGTH_SHORT).show();
                    setBusy(false);
                });
            } catch (Exception error) {
                finishIo(error);
            }
        });
    }

    private String displayName(Uri uri) {
        try (Cursor cursor = getContentResolver().query(uri, new String[]{OpenableColumns.DISPLAY_NAME},
                null, null, null)) {
            if (cursor != null && cursor.moveToFirst() && !cursor.isNull(0)) return cursor.getString(0);
        }
        String segment = uri.getLastPathSegment();
        return segment == null ? "Untitled" : segment;
    }

    private void finishIo(Exception error) {
        runOnUiThread(() -> {
            if (isDestroyed()) return;
            showError(error);
            setBusy(false);
        });
    }

    private void showError(Exception error) {
        Toast.makeText(this, error.getMessage(), Toast.LENGTH_LONG).show();
    }

    private void editHistory(boolean forward) {
        try {
            NativeEdit.history(forward);
            editor.update();
        } catch (RuntimeException error) {
            showError(error);
        }
    }

    @Override
    protected void onDestroy() {
        io.shutdownNow();
        super.onDestroy();
    }

    private final class EditorView extends View {
        private static final int COLOR = 0xa9eca4;
        private final RectF destination = new RectF();
        private final Paint checker = new Paint();
        private final Paint image = new Paint();
        private Bitmap bitmap;
        private int pointer = -1;

        EditorView() {
            super(MainActivity.this);
            setContentDescription("Sprite canvas");
            setFocusable(true);
            Bitmap tile = Bitmap.createBitmap(24, 24, Bitmap.Config.ARGB_8888);
            Canvas pattern = new Canvas(tile);
            pattern.drawColor(0xff34463d);
            Paint tint = new Paint();
            tint.setColor(0xff465c50);
            pattern.drawRect(0, 0, 12, 12, tint);
            pattern.drawRect(12, 12, 24, 24, tint);
            checker.setShader(new BitmapShader(tile, Shader.TileMode.REPEAT, Shader.TileMode.REPEAT));
            image.setFilterBitmap(false);
        }

        void reset(int width, int height) {
            bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
            pointer = -1;
            fit();
            update();
            invalidate();
        }

        void update() {
            int[] patch = NativeEdit.patch();
            if (patch == null) return;
            int x = patch[0], y = patch[1], width = patch[2], height = patch[3];
            bitmap.setPixels(patch, 4, width, x, y, width, height);
            float scale = destination.width() / bitmap.getWidth();
            invalidate((int) Math.floor(destination.left + x * scale),
                (int) Math.floor(destination.top + y * scale),
                (int) Math.ceil(destination.left + (x + width) * scale),
                (int) Math.ceil(destination.top + (y + height) * scale));
        }

        private void fit() {
            if (bitmap == null || getWidth() == 0 || getHeight() == 0) return;
            float scale = Math.min(Math.max(1, getWidth() - dp(20)) / (float) bitmap.getWidth(),
                Math.max(1, getHeight() - dp(20)) / (float) bitmap.getHeight());
            float width = bitmap.getWidth() * scale;
            float height = bitmap.getHeight() * scale;
            float left = (getWidth() - width) / 2;
            float top = (getHeight() - height) / 2;
            destination.set(left, top, left + width, top + height);
        }

        @Override
        protected void onSizeChanged(int w, int h, int oldw, int oldh) {
            fit();
        }

        @Override
        protected void onDraw(Canvas canvas) {
            if (bitmap == null || destination.isEmpty()) return;
            canvas.drawRect(destination, checker);
            canvas.drawBitmap(bitmap, null, destination, image);
        }

        private void sendTouch(int phase, float x, float y) {
            int px = Math.max(0, Math.min(bitmap.getWidth() - 1,
                (int) ((x - destination.left) * bitmap.getWidth() / destination.width())));
            int py = Math.max(0, Math.min(bitmap.getHeight() - 1,
                (int) ((y - destination.top) * bitmap.getHeight() / destination.height())));
            NativeEdit.touch(phase, px, py, COLOR);
            update();
        }

        @Override
        public boolean onTouchEvent(MotionEvent event) {
            if (busy || bitmap == null || destination.isEmpty()) return false;
            int action = event.getActionMasked(), index = event.getActionIndex();
            try {
                if (action == MotionEvent.ACTION_DOWN) {
                    if (!destination.contains(event.getX(), event.getY())) return false;
                    sendTouch(0, event.getX(), event.getY());
                    pointer = event.getPointerId(0);
                } else if (action == MotionEvent.ACTION_MOVE && pointer != -1) {
                    int finger = event.findPointerIndex(pointer);
                    if (finger != -1) sendTouch(1, event.getX(finger), event.getY(finger));
                } else if ((action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_POINTER_UP)
                        && pointer == event.getPointerId(index)) {
                    sendTouch(1, event.getX(index), event.getY(index));
                    sendTouch(2, event.getX(index), event.getY(index));
                    pointer = -1;
                    performClick();
                } else if (action == MotionEvent.ACTION_CANCEL && pointer != -1) {
                    sendTouch(3, 0, 0);
                    pointer = -1;
                }
            } catch (RuntimeException error) {
                pointer = -1;
                showError(error);
            }
            return true;
        }

        @Override
        public boolean performClick() {
            super.performClick();
            return true;
        }
    }
}
