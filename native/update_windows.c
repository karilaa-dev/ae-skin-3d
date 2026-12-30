#define WIN32_LEAN_AND_MEAN
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#include <windows.h>
#include <commctrl.h>
#include <stdint.h>

// Blood's unpackaged test executables have no Common Controls dependency.
// Resolve the API only when used, under the packaged EXE's v6 activation context.
static HRESULT show_dialog(const TASKDIALOGCONFIG *cfg, int *result) {
    HMODULE module = LoadLibraryExW(L"comctl32.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!module) return E_FAIL;
    typedef HRESULT (WINAPI *Show)(const TASKDIALOGCONFIG *, int *, int *, BOOL *);
    Show show = (Show)GetProcAddress(module, "TaskDialogIndirect");
    HRESULT hr = show ? show(cfg, result, NULL, NULL) : E_FAIL;
    FreeLibrary(module);
    return hr;
}

static WCHAR *wide(const char *text) {
    int count = MultiByteToWideChar(CP_UTF8, 0, text, -1, NULL, 0);
    WCHAR *s = LocalAlloc(LPTR, sizeof(WCHAR) * count);
    if (s) MultiByteToWideChar(CP_UTF8, 0, text, -1, s, count);
    return s;
}

static TASKDIALOGCONFIG dialog(HWND owner, const WCHAR *title) {
    TASKDIALOGCONFIG cfg = {0};
    cfg.cbSize = sizeof(cfg);
    cfg.hwndParent = owner;
    cfg.hInstance = GetModuleHandleW(NULL);
    cfg.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW | TDF_USE_HICON_MAIN;
    cfg.hMainIcon = LoadIconW(cfg.hInstance, MAKEINTRESOURCEW(1));
    if (!cfg.hMainIcon) cfg.hMainIcon = LoadIconW(NULL, MAKEINTRESOURCEW(32512));
    cfg.pszWindowTitle = L"AE Skin 3D";
    cfg.pszMainInstruction = title;
    return cfg;
}

// Only host-specific prompts (save, helper errors and fallback links) use
// TaskDialog. WinSparkle owns the update offer, download and progress UI.
int32_t skin_update_dialog(HWND owner, const char *title, const char *body,
    const char *action, const char *later) {
    WCHAR *strings[] = {wide(title), wide(body), wide(action), wide(later)};
    TASKDIALOGCONFIG cfg = dialog(owner, strings[0]);
    cfg.pszContent = strings[1];
    TASKDIALOG_BUTTON buttons[] = {{100, strings[2]}, {IDCANCEL, strings[3]}};
    if (*action) {
        cfg.pButtons = buttons;
        cfg.cButtons = 2;
        cfg.nDefaultButton = IDCANCEL;
    } else {
        cfg.dwCommonButtons = TDCBF_OK_BUTTON;
    }
    int result = 0;
    HRESULT hr = show_dialog(&cfg, &result);
    for (int i = 0; i < 4; ++i) LocalFree(strings[i]);
    return FAILED(hr) ? -1 : result;
}

// Resolve the pinned WinSparkle C ABI from the signed EXE, never the working
// directory. WinSparkle calls back from its own threads. Only Blood's main
// loop can commit an update or request that the editor close.
#define API(X) \
    X(void, init, (void)) \
    X(void, cleanup, (void)) \
    X(void, set_registry_path, (const char *)) \
    X(void, set_lang, (const char *)) \
    X(void, set_app_details, (const wchar_t *, const wchar_t *, const wchar_t *)) \
    X(void, set_app_build_version, (const wchar_t *)) \
    X(void, set_appcast_url, (const char *)) \
    X(int, set_eddsa_public_key, (const char *)) \
    X(void, set_automatic_check_for_updates, (int)) \
    X(void, set_update_skipped_callback, (void (__cdecl *)(void))) \
    X(void, set_update_dismissed_callback, (void (__cdecl *)(void))) \
    X(void, set_did_find_update_callback, (void (__cdecl *)(void))) \
    X(void, set_did_not_find_update_callback, (void (__cdecl *)(void))) \
    X(void, set_error_callback, (void (__cdecl *)(void))) \
    X(void, set_user_run_installer_callback, (int (__cdecl *)(const wchar_t *))) \
    X(void, check_update_with_ui, (void)) \
    X(void, check_update_without_ui, (void))

#define DECLARE(ret, name, args) static ret (__cdecl *ws_##name) args;
API(DECLARE)
static const char *settings_path = "Software\\Furry LLC\\AE Skin 3D\\WinSparkle";
static HMODULE updater;
static WCHAR *destination;
static volatile LONG result;
static volatile LONG background;
static volatile LONG skipped;

enum { WAITING, SKIPPED, READY, CLOSED, COPY_FAILED };

static void __cdecl skip(void) { InterlockedExchange(&skipped, 1); }
static void __cdecl dismissed(void) {
    InterlockedCompareExchange(&result, skipped ? SKIPPED : CLOSED, WAITING);
}
static void __cdecl no_offer(void) {
    // A silent check without a dialog has no dismissal callback.
    if (background) dismissed();
}
static void __cdecl found(void) { InterlockedExchange(&background, 0); }

static int __cdecl stage(const wchar_t *download) {
    // Returning zero would tell WinSparkle to execute the download directly.
    // Instead, keep the existing verified portable replacement protocol.
    BOOL ok = destination && CopyFileW(download, destination, TRUE);
    if (ok) DeleteFileW(download);
    InterlockedExchange(&result, ok ? READY : COPY_FAILED);
    return 1;
}

static const void *resource(int id, DWORD *size) {
    HRSRC info = FindResourceW(NULL, MAKEINTRESOURCEW(id), MAKEINTRESOURCEW(10));
    if (!info) return NULL;
    *size = SizeofResource(NULL, info);
    return LockResource(LoadResource(NULL, info));
}

int32_t skin_update_start(const char *path, const char *version, const char *lang) {
    DWORD size = 0, count = 0, key_size = 0;
    const void *dll = resource(2, &size);
    const void *pub = resource(3, &key_size);
    if (!dll || !size || !pub || key_size != 44 || !*path) return 0;
    char key[45] = {0};
    CopyMemory(key, pub, key_size);
    WCHAR *file = wide(path);
    if (!file) return 0;
    HANDLE out = CreateFileW(file, GENERIC_WRITE, 0, NULL, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, NULL);
    if (out != INVALID_HANDLE_VALUE) {
        BOOL ok = WriteFile(out, dll, size, &count, NULL);
        CloseHandle(out);
        if (ok && count == size)
            updater = LoadLibraryExW(file, NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
    LocalFree(file);
    if (!updater) return 0;
#define RESOLVE(ret, name, args) \
    ws_##name = (ret (__cdecl *) args)GetProcAddress(updater, "win_sparkle_" #name); \
    if (!ws_##name) goto fail;
    API(RESOLVE)
    if (!ws_set_eddsa_public_key(key)) goto fail;
    WCHAR *label = wide(version);
    if (!label) goto fail;
    ws_set_app_details(L"Furry LLC", L"AE Skin 3D", label);
    LocalFree(label);
    // Blood already compared the exact channel, SemVer and UTC timestamp.
    // A tag can supersede a newer-dated nightly with the same base version.
    ws_set_app_build_version(L"0");
    if (*lang) ws_set_lang(lang);
    ws_set_registry_path(settings_path);
    ws_set_automatic_check_for_updates(0);
    ws_set_update_skipped_callback(skip);
    ws_set_update_dismissed_callback(dismissed);
    ws_set_did_find_update_callback(found);
    ws_set_did_not_find_update_callback(no_offer);
    ws_set_error_callback(no_offer);
    ws_set_user_run_installer_callback(stage);
    ws_init();
    return 1;
fail:
    FreeLibrary(updater);
    updater = NULL;
    return 0;
}

void skin_update_check(const char *feed, const char *payload, int32_t manual) {
    LocalFree(destination);
    destination = wide(payload);
    InterlockedExchange(&skipped, 0);
    InterlockedExchange(&background, !manual);
    InterlockedExchange(&result, WAITING);
    ws_set_appcast_url(feed);
    if (manual) ws_check_update_with_ui();
    else ws_check_update_without_ui();
}

int32_t skin_update_poll(void) { return InterlockedCompareExchange(&result, 0, 0); }

void skin_update_close(void) {
    if (!updater) return;
    ws_cleanup();
    BOOL active = destination && result == WAITING;
    LocalFree(destination);
    // 0.9.4 joins the UI thread but not outstanding network workers.
    // On quit during a check, let process teardown unload the module.
    if (!active) FreeLibrary(updater);
}
