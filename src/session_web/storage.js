// Read the first browser release's IndexedDB only when no current library exists.
// The old database remains intact, including when migration runs out of quota.
export async function readLegacyLibrary() {
    const db = await new Promise((resolve, reject) => {
        const request = indexedDB.open("ae-skin-3d");
        request.onupgradeneeded = event => {
            if (event.oldVersion === 0) {
                // Probing an unused origin must not create an empty v1 database.
                request.transaction.abort();
                resolve(null);
            }
        };
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
    if (!db) return null;
    try {
        if (!db.objectStoreNames.contains("skins")) return null;
        const transaction = db.transaction(["skins", "preferences"]);
        const read = request => new Promise((resolve, reject) => {
            request.onsuccess = () => resolve(request.result);
            request.onerror = () => reject(request.error);
        });
        const [rows, last] = await Promise.all([
            read(transaction.objectStore("skins").getAll()),
            read(transaction.objectStore("preferences").get("selected")),
        ]);
        if (!rows.length && last === undefined) return null;
        const files = Object.create(null);
        let selected = null;
        for (const {id, name, png, model} of rows) {
            const path = "Skins/" + name;
            const bytes = new Uint8Array(png);
            let binary = "";
            for (let at = 0; at < bytes.length; at += 8192) {
                binary += String.fromCharCode(...bytes.subarray(at, at + 8192));
            }
            files[path] = {png: btoa(binary), model};
            if (id === last) selected = path;
        }
        return JSON.stringify({files, selected});
    } finally {
        db.close();
    }
}

// GPUI commits are synchronous. Hold a Web Lock around those commits so two
// tabs cannot both pass the same revision check and replace the same snapshot.
// A tab keeps its lease during a file dialog. Another editor requests a handoff
// on focus, or before handling pointer/keyboard input.
const lockName = "ae-skin-3d.library-writer";
let handoffs;
let releaseLease;
let queued = false;
let initialized;

function holdLease() {
    return new Promise(resolve => {
        releaseLease = () => {
            releaseLease = undefined;
            resolve();
        };
    });
}

function requestLease() {
    if (releaseLease || !handoffs) return;
    handoffs.postMessage("request");
    if (queued) return;
    queued = true;
    navigator.locks.request(lockName, () => {
        queued = false;
        return holdLease();
    }).catch(() => { queued = false; });
}

export function prepareWrites() {
    if (initialized) return initialized;
    if (!navigator.locks || !globalThis.BroadcastChannel) return Promise.resolve();
    handoffs = new BroadcastChannel(lockName);
    handoffs.onmessage = () => releaseLease?.();
    window.addEventListener("focus", requestLease);
    window.addEventListener("pointerdown", requestLease, true);
    window.addEventListener("keydown", requestLease, true);
    document.addEventListener("visibilitychange", () => {
        if (document.hidden) releaseLease?.();
        else requestLease();
    });
    window.addEventListener("pagehide", () => releaseLease?.());
    window.addEventListener("pageshow", requestLease);
    initialized = new Promise((ready, fail) => {
        navigator.locks.request(lockName, {ifAvailable: true}, lock => {
            if (!lock) {
                // Hydration still proceeds while the previous tab yields.
                requestLease();
                ready();
                return;
            }
            const held = holdLease();
            ready();
            return held;
        }).catch(fail);
    });
    return initialized;
}

export function canWrite() {
    if (!handoffs || releaseLease) return true;
    requestLease();
    return false;
}
