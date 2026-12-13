package dev.i234.rabbithole;

import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.ServiceConnection;
import android.os.Binder;
import android.os.Build;
import android.os.IBinder;
import android.os.Parcel;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.os.RemoteException;
import android.os.UserHandle;
import android.util.Log;

import java.io.IOException;
import java.util.concurrent.ConcurrentHashMap;

import static dev.i234.rabbithole.IsolatedRenderer.*;

/** Owns the service bindings for the lab and full-browser preview. */
public abstract class RendererActivity extends MainActivity {
    private final ConcurrentHashMap<Integer, Link> links = new ConcurrentHashMap<>();
    private final boolean[] occupied = new boolean[SLOTS.length];
    private int nextSlot;
    private volatile boolean destroying;

    /** Called by winit. Duplicate the fd before returning and bind asynchronously. */
    public final boolean bindRenderer(int id, int fd, int port) {
        if (destroying || id <= 0 || fd < 0 || !acceptsRendererPort(port)) return false;
        try {
            Link link = new Link(id, ParcelFileDescriptor.fromFd(fd), port);
            if (links.putIfAbsent(id, link) != null) {
                link.closeSocket();
                return false;
            }
            runOnUiThread(link::bind);
            return true;
        } catch (IOException e) {
            Log.e(TAG, "Cannot duplicate socket", e);
            return false;
        }
    }

    public final int rendererPid(int id) {
        Link link = links.get(id);
        return link == null ? 0 : link.pid;
    }

    public final boolean rendererReady(int id) {
        Link link = links.get(id);
        if (link == null || link.pid <= 0 || !link.socketTransferred()) return false;
        try {
            if (!probePath(id, "after").equals(link.probePath)) return false;
        } catch (IOException e) {
            Log.e(TAG, "Post-check failed", e);
            return false;
        }
        runOnUiThread(() -> {
            if (links.get(id) != link) return;
            link.ready = true;
            onRendererReady(link);
        });
        return true;
    }

    public final void unbindRenderer(int id) {
        runOnUiThread(() -> {
            Link link = links.get(id);
            if (link != null) link.close();
        });
    }

    @Override protected void onDestroy() {
        destroying = true;
        for (Link link : links.values()) link.close();
        super.onDestroy();
    }

    final Link rendererLink(int id) {
        return links.get(id);
    }

    // The full browser starts a renderer with just the channel. The lab adds
    // its fixture port, private file probe and test controls through these hooks.
    boolean acceptsRendererPort(int port) { return port == 0; }
    String probePath(int id, String stage) throws IOException { return ""; }
    boolean rejectRendererBinding() { return false; }
    void onRendererReady(Link link) {}
    void onRendererClosed(Link link) {}

    final class Link extends Binder implements ServiceConnection {
        final int id, port;
        private volatile int slot = -1;
        private boolean bound, reject;
        boolean ready;
        volatile int pid, uid;
        private IBinder service;
        private volatile String probePath;
        private ParcelFileDescriptor socket;
        private boolean transferred;

        Link(int id, ParcelFileDescriptor socket, int port) {
            this.id = id;
            this.port = port;
            this.socket = socket;
        }

        void bind() {
            if (links.get(id) != this) return;
            if (destroying || isFinishing()) {
                close();
                return;
            }
            reject = rejectRendererBinding();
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
                probePath = RendererActivity.this.probePath(id, "before");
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
            if (service != null || !getPackageName().equals(name.getPackageName())
                    || !SLOTS[slot].getName().equals(name.getClassName())) {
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
                reply.writeString(probePath);
                socket.writeToParcel(reply, 0);
                transferred = true;
                return true;
            } finally {
                closeSocket();
            }
        }

        private synchronized boolean socketTransferred() {
            return transferred && links.get(id) == this;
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
            onRendererClosed(this);
        }
    }
}
