// Exercise the production bridge and its actual wxWidgets buttons. Never
// send input to a window belonging to a different test or desktop process.
#include "../native/update_windows.c"
#include <stdio.h>
#include <stdlib.h>

static const wchar_t *wanted;
static HWND button;

static BOOL CALLBACK find_button(HWND hwnd, LPARAM arg) {
    (void)arg;
    wchar_t label[128];
    if (IsWindowVisible(hwnd) && IsWindowEnabled(hwnd) &&
        GetWindowTextW(hwnd, label, 128) && !lstrcmpiW(label, wanted)) {
        button = hwnd;
        return FALSE;
    }
    return TRUE;
}

static BOOL CALLBACK find_dialog(HWND hwnd, LPARAM arg) {
    DWORD pid;
    GetWindowThreadProcessId(hwnd, &pid);
    if (pid == GetCurrentProcessId()) EnumChildWindows(hwnd, find_button, arg);
    return !button;
}

static HWND wait_control(const wchar_t *name) {
    wanted = name;
    for (int i = 0; i < 240; ++i) {
        button = NULL;
        EnumWindows(find_dialog, 0);
        if (button) return button;
        if (result != WAITING) break;
        Sleep(50);
    }
    fwprintf(stderr, L"Missing WinSparkle button: %ls, event %ld\n", name, result);
    exit(2);
}

static void click(const wchar_t *name) {
    if (!PostMessageW(wait_control(name), BM_CLICK, 0, 0)) exit(3);
    Sleep(300);
}

static void expect(int expected) {
    for (int i = 0; i < 150 && !skin_update_poll(); ++i) Sleep(50);
    if (skin_update_poll() != expected) exit(4);
}

int main(int argc, char **argv) {
    if (argc != 5) return 5;
    char name[128];
    snprintf(name, sizeof(name), "Software\\AESkinWinSparkleTest-%lu", GetCurrentProcessId());
    settings_path = name;
    if (!skin_update_start(argv[1], "0.0.1", "en_US")) return 7;
    skin_update_check(argv[2], argv[3], 0);
    click(L"Skip this version");
    expect(SKIPPED);
    skin_update_check(argv[2], argv[3], 1);
    click(L"Remind me later");
    expect(CLOSED);
    skin_update_check(argv[2], argv[3], 1);
    click(L"Install update");
    wait_control(L"The update is improperly signed.");
    click(L"Cancel");
    expect(CLOSED);
    if (GetFileAttributesA(argv[3]) != INVALID_FILE_ATTRIBUTES) return 8;
    skin_update_check(argv[4], argv[3], 1);
    click(L"Install update");
    wait_control(L"Ready to install.");
    click(L"Install update");
    expect(READY);
    skin_update_close();
    RegDeleteTreeA(HKEY_CURRENT_USER, name);
    puts("WinSparkle automatic offer, skip, manual recheck, later, bad signature rejection, signed download and staging passed");
    return 0;
}
