package dev.i234.rabbithole;

import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;

/** Full browser with the renderer mode selected at build time. */
public final class PreviewActivity extends RendererActivity {
    @Override protected void onCreate(Bundle state) {
        setIntent(webIntent(getIntent()));
        super.onCreate(state);
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(webIntent(intent));
    }

    private Intent webIntent(Intent intent) {
        // NativeActivity needs its explicit component during onCreate, even
        // if an untrusted intent supplies no usable navigation.
        Intent launch = new Intent(this, PreviewActivity.class).setAction(Intent.ACTION_MAIN);
        if (intent == null || !Intent.ACTION_VIEW.equals(intent.getAction())) return launch;
        Uri uri = intent.getData();
        if (uri == null) return launch;
        uri = uri.normalizeScheme();
        String scheme = uri.getScheme();
        if (!("http".equals(scheme) || "https".equals(scheme)) || !uri.isHierarchical()
                || uri.getHost() == null || uri.getHost().isEmpty()) {
            return launch;
        }
        return launch.setAction(Intent.ACTION_VIEW).setData(uri)
                .setFlags(intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY);
    }
}
