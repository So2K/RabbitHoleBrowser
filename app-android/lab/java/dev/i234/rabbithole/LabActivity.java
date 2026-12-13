package dev.i234.rabbithole;

import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Rect;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Bundle;
import android.os.Process;
import android.util.Log;
import android.view.Gravity;
import android.view.View;
import android.view.ViewTreeObserver;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.PopupWindow;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;

import static dev.i234.rabbithole.IsolatedRenderer.*;

/** Only present in the lab APK. Renderer controls belong to the browser. */
public final class LabActivity extends RendererActivity {
    private static native void nativeLabAction(int action);
    private PopupWindow controls;
    private final ViewTreeObserver.OnGlobalLayoutListener positionControls = this::positionControls;
    private TextView status;
    private Button end, fail;
    private LinearLayout row;
    private PopupWindow recovery;
    private TextView notice;
    private int displayed;
    private boolean fixture, stopped, rejectNext;
    private File probe;

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    private Button button(String text, int action, int bg, int fg) {
        Button b = new Button(this);
        b.setText(text);
        b.setTextColor(fg);
        b.setTextSize(14);
        b.setAllCaps(false);
        b.setMinHeight(0);
        b.setMinimumHeight(0);
        b.setFilterTouchesWhenObscured(true);
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(bg);
        shape.setCornerRadius(dp(10));
        b.setBackground(shape);
        b.setOnClickListener(v -> {
            try {
                if (action == 3) {
                    if (displayed != 0 || !fixture || rejectNext) return;
                    rejectNext = true;
                    fail.setEnabled(false);
                }
                nativeLabAction(action == 3 ? 1 : action);
            } catch (UnsatisfiedLinkError e) {
                status.setText("Waiting for browser startup");
            }
        });
        return b;
    }

    @Override protected void onCreate(Bundle state) {
        // The lab always boots its own corpus, even for an explicit intent.
        setIntent(new Intent(this, LabActivity.class).setAction(Intent.ACTION_MAIN));
        super.onCreate(state);
        LinearLayout dock = new LinearLayout(this);
        dock.setOrientation(LinearLayout.VERTICAL);
        dock.setPadding(dp(16), dp(10), dp(16), dp(12));
        dock.setBackgroundColor(0xff103d34);
        status = new TextView(this);
        status.setTextColor(Color.WHITE);
        status.setTextSize(13);
        status.setGravity(Gravity.CENTER);
        status.setText("Starting the browser…");
        dock.addView(status);
        row = new LinearLayout(this);
        row.setPadding(0, dp(9), 0, 0);
        end = button("End renderer", 2, 0xff286052, Color.WHITE);
        end.setVisibility(View.GONE);
        LinearLayout.LayoutParams left = new LinearLayout.LayoutParams(0, dp(42), 1);
        left.rightMargin = dp(8);
        row.addView(end, left);
        fail = button("Test failed bind", 3, 0xff286052, Color.WHITE);
        fail.setVisibility(View.GONE);
        row.addView(fail, left);
        row.addView(button("Reload test", 1, 0xffc0f1ad, 0xff103d34),
                new LinearLayout.LayoutParams(0, dp(42), 1));
        dock.addView(row);
        // NativeActivity draws directly to the window surface. Host the
        // controls in a non-focusable child window, above the browser toolbar.
        controls = new PopupWindow(dock, -1, -2, false);
        status.setOnClickListener(v -> {
            row.setVisibility(row.isShown() ? View.GONE : View.VISIBLE);
            controls.update();
        });
        status.setOnLongClickListener(v -> {
            boolean portrait = getResources().getConfiguration().orientation == Configuration.ORIENTATION_PORTRAIT;
            setRequestedOrientation(portrait ? ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
                    : ActivityInfo.SCREEN_ORIENTATION_PORTRAIT);
            return true;
        });
        notice = new TextView(this);
        notice.setGravity(Gravity.CENTER);
        notice.setTextSize(17);
        notice.setTextColor(0xff103d34);
        notice.setPadding(dp(18), dp(20), dp(18), dp(20));
        GradientDrawable card = new GradientDrawable();
        card.setColor(0xffe6f4e3);
        card.setCornerRadius(dp(18));
        notice.setBackground(card);
        recovery = new PopupWindow(notice, dp(296), -2, false);
        View decor = getWindow().getDecorView();
        decor.getViewTreeObserver().addOnGlobalLayoutListener(positionControls);
        decor.post(this::positionControls);
    }

    private void positionControls() {
        View decor = getWindow().getDecorView();
        if (isFinishing() || isDestroyed() || !decor.isAttachedToWindow()) return;
        // A non-focusable popup otherwise covers the bottom keyboard rows.
        Rect visible = new Rect();
        decor.getWindowVisibleDisplayFrame(visible);
        WindowInsets insets = decor.getRootWindowInsets();
        int bottom = insets == null ? 0 : insets.getStableInsetBottom();
        boolean keyboard = Build.VERSION.SDK_INT >= 30 && insets != null
                ? insets.isVisible(WindowInsets.Type.ime())
                : visible.height() < getResources().getDisplayMetrics().heightPixels * 0.72f;
        if (keyboard) {
            controls.dismiss();
            return;
        }
        int offset = bottom + dp(54);
        if (controls.isShowing()) {
            controls.update(0, offset, -1, -1);
        } else {
            controls.showAtLocation(decor, Gravity.BOTTOM, 0, offset);
        }
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(new Intent(this, LabActivity.class).setAction(Intent.ACTION_MAIN));
    }

    @Override protected void onDestroy() {
        getWindow().getDecorView().getViewTreeObserver().removeOnGlobalLayoutListener(positionControls);
        if (recovery != null) recovery.dismiss();
        if (controls != null) controls.dismiss();
        super.onDestroy();
    }

    /** Follow the foreground tab even when several share a service. */
    public void showLabTab(int id, boolean local) {
        runOnUiThread(() -> {
            displayed = id;
            fixture = local;
            updatePanel();
        });
    }

    private void updatePanel() {
        if (isFinishing() || isDestroyed()) return;
        Link link = rendererLink(displayed);
        String app = "App " + Process.myPid() + " (UID " + Process.myUid() + ")";
        boolean idle = displayed == 0;
        end.setVisibility(!idle && displayed != -1 && fixture ? View.VISIBLE : View.GONE);
        end.setEnabled(link != null && link.ready);
        fail.setVisibility(idle && fixture ? View.VISIBLE : View.GONE);
        fail.setEnabled(!rejectNext);
        if (!idle) recovery.dismiss();
        if (displayed == -1) {
            status.setText(app + "  ·  Thread control");
        } else if (idle) {
            row.setVisibility(View.VISIBLE);
            String reason = stopped ? "Renderer stopped" : "Isolation failed";
            status.setText(app + "  ·  " + reason);
            notice.setText(reason + "\n\nThe browser is still running.\nTap Reload test to continue.");
            Log.i(TAG, "Recovery panel: " + reason);
            View decor = getWindow().getDecorView();
            if (decor.isAttachedToWindow() && !recovery.isShowing()) {
                recovery.showAtLocation(decor, Gravity.CENTER, 0, -dp(30));
            }
        } else if (link == null || !link.ready) {
            status.setText(app + "  ·  Starting isolated renderer…");
        } else {
            status.setText(app + "  ·  Renderer " + link.pid + " (UID " + link.uid + ")"
                    + "\nPrivate file and direct TCP blocked");
        }
        controls.update();
    }

    public void endTestRenderer(int id) {
        runOnUiThread(() -> {
            Link link = rendererLink(id);
            if (displayed == id && fixture && link != null && link.ready) {
                end.setEnabled(false);
                Log.i(TAG, "Stopping test renderer pid=" + link.pid + " id=" + id);
                link.send(END);
            }
        });
    }

    @Override boolean rejectRendererBinding() {
        boolean reject = rejectNext;
        rejectNext = false;
        stopped = false;
        return reject;
    }

    @Override void onRendererReady(Link link) {
        if (displayed == link.id) updatePanel();
    }

    @Override void onRendererClosed(Link link) {
        String[] descriptors = new File("/proc/self/fd").list();
        Log.i(TAG, "Unbound id=" + link.id + " pid=" + link.pid + " ready=" + link.ready
                + " browser_fds=" + (descriptors == null ? "unknown" : descriptors.length));
        if (displayed == link.id || displayed == 0) stopped = link.ready;
    }

    @Override boolean acceptsRendererPort(int port) {
        return port > 0 && port <= 65535;
    }

    @Override synchronized String probePath(int id, String stage) throws IOException {
        if (probe == null) {
            File file = new File(getFilesDir(), "isolation-test.bin");
            try (FileOutputStream stream = new FileOutputStream(file)) {
                stream.write(123);
            }
            probe = file;
        }
        try (FileInputStream stream = new FileInputStream(probe)) {
            if (stream.read() != 123) throw new IOException("Private control mismatch");
        }
        Log.i(TAG, "Private file control OK id=" + id + " " + stage
                + " app pid=" + Process.myPid() + " uid=" + Process.myUid());
        return probe.getPath();
    }
}
