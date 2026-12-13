package dev.i234.rabbithole;

import android.app.Service;
import android.content.Intent;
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
import java.util.concurrent.atomic.AtomicBoolean;

/** One instance and one socket per isolated process, never an Activity. */
public abstract class IsolatedRenderer extends Service {
    public static final class R0 extends IsolatedRenderer {}
    public static final class R1 extends IsolatedRenderer {}
    public static final class R2 extends IsolatedRenderer {}
    public static final class R3 extends IsolatedRenderer {}
    public static final class R4 extends IsolatedRenderer {}
    public static final class R5 extends IsolatedRenderer {}

    static final Class<?>[] SLOTS = {R0.class, R1.class, R2.class, R3.class, R4.class, R5.class};
    static final String DESCRIPTOR = "dev.i234.rabbithole.IRenderer";
    static final int CONNECT = IBinder.FIRST_CALL_TRANSACTION;
    static final int SOCKET = CONNECT + 1;
    static final int END = CONNECT + 2;
    static final String TAG = "RHIsolation";

    private static native boolean startNative(int fd, int id, int port, String probe);
    private static native void notifyMemoryPressure();
    private static final AtomicBoolean started = new AtomicBoolean();
    private volatile int owner = -1;
    private volatile boolean testBinding;
    private volatile boolean nativeRunning;

    private static boolean isolated() {
        return Build.VERSION.SDK_INT >= 28 ? Process.isIsolated() : !Process.isApplicationUid(Process.myUid());
    }

    private static void exitService() {
        // Never signal the activity or an arbitrary pid, even on a bad manifest.
        if (isolated()) Process.killProcess(Process.myPid());
    }

    private final Binder binder = new Binder() {
        @Override protected boolean onTransact(int code, Parcel data, Parcel response, int flags)
                throws RemoteException {
            if (code != CONNECT && code != END) return super.onTransact(code, data, response, flags);
            data.enforceInterface(DESCRIPTOR);
            int caller = Binder.getCallingUid();
            if (!isolated() || caller == Process.myUid() || !Process.isApplicationUid(caller)
                    || !Process.myUserHandle().equals(UserHandle.getUserHandleForUid(caller))) {
                throw new SecurityException("Invalid isolated service binding");
            }
            if (code == END) {
                if (owner == caller && testBinding) exitService();
                return true;
            }
            if (!started.compareAndSet(false, true)) return false;
            owner = caller;
            IBinder callback = data.readStrongBinder();
            Parcel request = Parcel.obtain();
            Parcel reply = Parcel.obtain();
            boolean running = false;
            try {
                // A synchronous reverse call gives the browser kernel-supplied
                // credentials before it writes the descriptor into the reply.
                request.writeInterfaceToken(DESCRIPTOR);
                if (callback == null || !callback.transact(SOCKET, request, reply, 0)) return false;
                reply.readException();
                int id = reply.readInt();
                int port = reply.readInt();
                String file = reply.readString();
                try (ParcelFileDescriptor socket = ParcelFileDescriptor.CREATOR.createFromParcel(reply)) {
                    if (id <= 0 || port < 0 || port > 65535 || file == null || (port == 0) != file.isEmpty()) {
                        return false;
                    }
                    testBinding = port != 0;
                    System.loadLibrary("rabbithole");
                    running = startNative(socket.getFd(), id, port, file);
                    nativeRunning = running;
                    return running;
                }
            } catch (IOException | RuntimeException | LinkageError e) {
                Log.e(TAG, "Renderer bootstrap failed", e);
                return false;
            } finally {
                reply.recycle();
                request.recycle();
                if (!running) exitService();
            }
        }
    };

    @Override public IBinder onBind(Intent intent) {
        return isolated() ? binder : null;
    }

    @Override public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        if (nativeRunning && (level == TRIM_MEMORY_RUNNING_LOW || level == TRIM_MEMORY_RUNNING_CRITICAL
                || level >= TRIM_MEMORY_BACKGROUND)) {
            notifyMemoryPressure();
        }
    }

    @Override public void onLowMemory() {
        super.onLowMemory();
        if (nativeRunning) notifyMemoryPressure();
    }

    @Override public boolean onUnbind(Intent intent) {
        nativeRunning = false;
        exitService();
        return false;
    }
}
