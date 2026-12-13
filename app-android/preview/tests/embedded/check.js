function recordEmbedded(name) {
    fetch('/embedded/event/' + name).catch(() => {});
}

function canReadEmbeddedDocument(target) {
    try { return Boolean(target && target.document && target.document.body); }
    catch (_) { return false; }
}
