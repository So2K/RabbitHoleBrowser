package dev.i234.rabbithole;

import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.ServiceConnection;
import android.content.pm.ActivityInfo;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Rect;
import android.graphics.drawable.GradientDrawable;
import android.os.Binder;
import android.os.Build;
import android.os.Bundle;
import android.os.IBinder;
import android.os.Parcel;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.os.RemoteException;
import android.os.UserHandle;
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
import java.util.concurrent.ConcurrentHashMap;

import static dev.i234.rabbithole.IsolatedRenderer.*;

/** Only present in the lab APK. Renderer controls belong to the browser. */
public final class LabActivity extends MainActivity {
    private static native void nativeLabAction(int action);
    private final ConcurrentHashMap<Integer, Link> links = new ConcurrentHashMap<>();
    private final boolean[] occupied = new boolean[SLOTS.length];
    private int nextSlot;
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
        for (Link link : links.values()) link.close();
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
        Link link = links.get(displayed);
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

    /** Called by winit. Duplicate the fd before returning and bind asynchronously. */
    public boolean bindRenderer(int id, int fd, int port) {
        try {
            Link link = new Link(id, ParcelFileDescriptor.fromFd(fd), port);
            links.put(id, link);
            runOnUiThread(() -> link.bind());
            return true;
        } catch (IOException e) {
            Log.e(TAG, "Cannot duplicate socket", e);
            return false;
        }
    }

    public int rendererPid(int id) {
        Link link = links.get(id);
        return link == null ? 0 : link.pid;
    }

    public boolean rendererReady(int id) {
        Link current = links.get(id);
        if (current == null || current.pid <= 0 || !current.socketTransferred()) return false;
        try {
            if (!privateProbe(id, "after").equals(current.file)) return false;
        } catch (IOException e) {
            Log.e(TAG, "Post-check failed", e);
            return false;
        }
        runOnUiThread(() -> {
            Link link = links.get(id);
            if (link == null) return;
            link.ready = true;
            if (displayed == id) updatePanel();
        });
        return true;
    }

    public void unbindRenderer(int id) {
        runOnUiThread(() -> {
            Link link = links.get(id);
            if (link != null) link.close();
        });
    }

    public void endTestRenderer(int id) {
        runOnUiThread(() -> {
            Link link = links.get(id);
            if (displayed == id && fixture && link != null && link.ready) {
                end.setEnabled(false);
                Log.i(TAG, "Stopping test renderer pid=" + link.pid + " id=" + id);
                link.send(END);
            }
        });
    }

    private synchronized File privateProbe(int id, String stage) throws IOException {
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
        return probe;
    }

    private final class Link extends Binder implements ServiceConnection {
        final int id, port;
        int slot = -1;
        boolean bound, ready, reject;
        volatile int pid, uid;
        IBinder service;
        volatile File file;
        private ParcelFileDescriptor socket;

        Link(int id, ParcelFileDescriptor socket, int port) {
            this.id = id;
            this.port = port;
            this.socket = socket;
        }

        void bind() {
            if (links.get(id) != this) return;
            reject = rejectNext;
            rejectNext = false;
            stopped = false;
            for (int n = 0; n < occupied.length; n++) {
                int i = nextSlot;
                nextSlot = (i + 1) % occupied.length;
                if (!occupied[i]) {
                    slot = i;
                    occupied[i] = true;
                    break;
                }
            }
            if (slot < 0) {
                Log.e(TAG, "No available isolated service");
                close();
                return;
            }
            try {
                file = privateProbe(id, "before");
                Context context = getApplicationContext();
                bound = true;
                if (context.bindService(new Intent(context, SLOTS[slot]), this, Context.BIND_AUTO_CREATE)) return;
                Log.e(TAG, "Service binding refused");
            } catch (IOException | RuntimeException e) {
                Log.e(TAG, "Service binding failed", e);
            }
            close();
        }

        @Override public void onServiceConnected(ComponentName name, IBinder binder) {
            if (links.get(id) != this) return;
            // Do not hand a restarted process a previous generation's socket.
            if (service != null || !SLOTS[slot].getName().equals(name.getClassName())) {
                close();
                return;
            }
            if (reject) {
                Log.i(TAG, "Test rejection before socket handoff id=" + id);
                close();
                return;
            }
            service = binder;
            send(CONNECT);
        }

        void send(int code) {
            Parcel request = Parcel.obtain();
            try {
                request.writeInterfaceToken(DESCRIPTOR);
                if (code == CONNECT) request.writeStrongBinder(this);
                if (service != null && service.transact(code, request, null, IBinder.FLAG_ONEWAY)) return;
            } catch (RemoteException | RuntimeException e) {
                Log.e(TAG, "Service command failed", e);
            } finally {
                request.recycle();
            }
            close();
        }

        /** Binder thread. The OS supplies both ids, never the parcel. */
        @Override protected synchronized boolean onTransact(int code, Parcel data, Parcel reply, int flags)
                throws RemoteException {
            if (code != SOCKET) return super.onTransact(code, data, reply, flags);
            data.enforceInterface(DESCRIPTOR);
            int callerPid = Binder.getCallingPid();
            int callerUid = Binder.getCallingUid();
            boolean isolated = Build.VERSION.SDK_INT >= 34
                    ? Process.isIsolatedUid(callerUid) : !Process.isApplicationUid(callerUid);
            if (socket == null || reply == null || links.get(id) != this || !isolated
                    || callerPid <= 0 || callerPid == Process.myPid() || callerUid == Process.myUid()
                    || !Process.myUserHandle().equals(UserHandle.getUserHandleForUid(callerUid))) {
                throw new SecurityException("Invalid isolated renderer identity");
            }
            uid = callerUid;
            pid = callerPid;
            Log.i(TAG, "Binder id=" + id + " slot=" + slot + " app pid=" + Process.myPid()
                    + " uid=" + Process.myUid() + " renderer pid=" + pid + " uid=" + uid);
            try {
                reply.writeNoException();
                reply.writeInt(id);
                reply.writeInt(port);
                reply.writeString(file.getPath());
                socket.writeToParcel(reply, 0);
                return true;
            } finally {
                closeSocket();
            }
        }

        synchronized boolean socketTransferred() {
            return socket == null && links.get(id) == this;
        }

        private synchronized void closeSocket() {
            if (socket == null) return;
            try {
                socket.close();
            } catch (IOException e) {
                Log.w(TAG, "Closing renderer socket", e);
            }
            socket = null;
        }

        @Override public void onServiceDisconnected(ComponentName name) { close(); }
        @Override public void onBindingDied(ComponentName name) { close(); }
        @Override public void onNullBinding(ComponentName name) { close(); }

        void close() {
            if (!links.remove(id, this)) return;
            closeSocket();
            if (slot >= 0) occupied[slot] = false;
            if (bound) {
                try {
                    getApplicationContext().unbindService(this);
                } catch (IllegalArgumentException e) {
                    Log.w(TAG, "Binding was never registered", e);
                }
                bound = false;
            }
            String[] descriptors = new File("/proc/self/fd").list();
            Log.i(TAG, "Unbound id=" + id + " pid=" + pid + " ready=" + ready
                    + " browser_fds=" + (descriptors == null ? "unknown" : descriptors.length));
            if (displayed == id || displayed == 0) stopped = ready;
        }
    }
}
