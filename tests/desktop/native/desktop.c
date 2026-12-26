// Windows services for the desktop tests: starts Grif, finds its windows, posts clicks and keys to them,
// reads them as a screen reader does, and shows two windows of the tests' own. Text is UTF-8.
#include <windows.h>
#include <windowsx.h>
#include <psapi.h>
#include <shellapi.h>
#include <shellscalingapi.h>
#include <uiautomation.h>
#include <limits.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#ifndef MN_GETHMENU
#define MN_GETHMENU 0x01E1
#endif

static wchar_t *wide(const uint8_t *text, size_t len) {
    int n = len == 0 ? 0 : MultiByteToWideChar(CP_UTF8, 0, (const char *)text, (int)len, NULL, 0);
    wchar_t *out = calloc((size_t)n + 1, sizeof *out);
    if (out != NULL && n > 0) MultiByteToWideChar(CP_UTF8, 0, (const char *)text, (int)len, out, n);
    return out;
}

typedef struct {
    uint8_t *out;
    size_t cap, len;
} Text;

static void text_add(Text *t, const wchar_t *text) {
    size_t room = t->cap - t->len;
    int n = room > INT_MAX ? 0 : WideCharToMultiByte(CP_UTF8, 0, text, (int)wcslen(text), (char *)t->out + t->len, (int)room, NULL, NULL);
    if (n > 0) t->len += (size_t)n;
}

// ---- Programs ------------------------------------------------------------------------------

// Call once first. Everything started later ends with this process, even if a test crashes.
void desktop_prepare(void) {
    SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE);
    HANDLE job = CreateJobObjectW(NULL, NULL);
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits = {.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE};
    SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits, sizeof limits);
    AssignProcessToJobObject(job, GetCurrentProcess());
}

// Runs `command` with GRIF_CONFIG set to `config` and its output going to the file `log`. 0 on failure.
int64_t desktop_start(const uint8_t *command, size_t command_len, const uint8_t *config, size_t config_len, const uint8_t *log, size_t log_len) {
    wchar_t *line = wide(command, command_len), *settings = wide(config, config_len), *to = wide(log, log_len);
    SECURITY_ATTRIBUTES inherit = {sizeof inherit, NULL, TRUE};
    HANDLE file = CreateFileW(to, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE, &inherit, OPEN_ALWAYS, 0, NULL);
    STARTUPINFOW start = {.cb = sizeof start, .dwFlags = STARTF_USESTDHANDLES, .hStdOutput = file, .hStdError = file};
    PROCESS_INFORMATION process = {0};
    SetEnvironmentVariableW(L"GRIF_CONFIG", settings);
    bool ok = CreateProcessW(NULL, line, NULL, NULL, TRUE, 0, NULL, NULL, &start, &process);
    if (ok) CloseHandle(process.hThread);
    if (file != INVALID_HANDLE_VALUE) CloseHandle(file);
    free(line);
    free(settings);
    free(to);
    return ok ? (int64_t)(intptr_t)process.hProcess : 0;
}

uint32_t desktop_pid(int64_t process) { return GetProcessId((HANDLE)(intptr_t)process); }

// The exit code, or -1 when it is still running after `ms`.
int64_t desktop_exit(int64_t process, uint32_t ms) {
    DWORD code = 0;
    if (WaitForSingleObject((HANDLE)(intptr_t)process, ms) != WAIT_OBJECT_0) return -1;
    GetExitCodeProcess((HANDLE)(intptr_t)process, &code);
    return code;
}

void desktop_end(int64_t process) {
    HANDLE handle = (HANDLE)(intptr_t)process;
    TerminateProcess(handle, 1);
    WaitForSingleObject(handle, 5000);
    CloseHandle(handle);
}

// Private memory in KiB.
uint64_t desktop_memory(int64_t process) {
    PROCESS_MEMORY_COUNTERS_EX counters = {.cb = sizeof counters};
    if (!K32GetProcessMemoryInfo((HANDLE)(intptr_t)process, (PROCESS_MEMORY_COUNTERS *)&counters, sizeof counters)) return 0;
    return counters.PrivateUsage / 1024;
}

void desktop_sleep(uint32_t ms) { Sleep(ms); }

// ---- Grif's windows ------------------------------------------------------------------------

typedef struct {
    DWORD pid;
    uint32_t kind;
    const wchar_t *title;
    HWND found;
} Search;

enum { SHELL, SELECTOR, BAR, FRAME, ORDINARY, GUIDE };

// Which of Grif's overlays a window is. The outline lets clicks through, except in the ready state: then
// only its size tells it from the bar, which is always 270 x 40 at the 100% these tests need. While a
// ready area is dragged, click-through guides cover whole screens.
static uint32_t overlay_kind(HWND window) {
    LONG style = GetWindowLongW(window, GWL_EXSTYLE);
    RECT r = {0};
    MONITORINFO monitor = {.cbSize = sizeof monitor};
    if ((style & WS_EX_NOACTIVATE) == 0) return SELECTOR;
    GetWindowRect(window, &r);
    if ((style & WS_EX_TRANSPARENT) == 0) return r.right - r.left == 270 && r.bottom - r.top == 40 ? BAR : FRAME;
    GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &monitor);
    return EqualRect(&r, &monitor.rcMonitor) ? GUIDE : FRAME;
}

static BOOL CALLBACK search_each(HWND window, LPARAM data) {
    Search *s = (Search *)data;
    DWORD pid = 0;
    wchar_t class[80], title[200];
    GetWindowThreadProcessId(window, &pid);
    if (pid != s->pid || GetClassNameW(window, class, 80) == 0) return TRUE;
    if (s->kind == SHELL) {
        if (wcscmp(class, L"GrifShell") != 0) return TRUE;
    } else if (!IsWindowVisible(window)) {
        return TRUE;
    } else if (s->kind == ORDINARY) {
        GetWindowTextW(window, title, 200);
        if (wcscmp(class, L"BloodUiWindowClass") != 0 || wcscmp(title, s->title) != 0) return TRUE;
    } else {
        if (wcscmp(class, L"GrifOverlay") != 0 || overlay_kind(window) != s->kind) return TRUE;
    }
    s->found = window;
    return FALSE;
}

// A visible window of process `pid`, or 0. `title` counts only for ordinary windows.
int64_t desktop_window(uint32_t pid, uint32_t kind, const uint8_t *title, size_t len) {
    wchar_t *text = wide(title, len);
    Search s = {pid, kind, text, NULL};
    EnumWindows(search_each, (LPARAM)&s);
    free(text);
    return (int64_t)(intptr_t)s.found;
}

void desktop_post(int64_t window, uint32_t message, uint64_t w, int64_t l) {
    PostMessageW((HWND)(intptr_t)window, message, (WPARAM)w, (LPARAM)l);
}

// What Explorer tells every program after it restarts.
void desktop_taskbar_created(int64_t window) {
    PostMessageW((HWND)(intptr_t)window, RegisterWindowMessageW(L"TaskbarCreated"), 0, 0);
}

// The open menu's items, one a line and without separators. Returns the bytes written, 0 with no menu.
uint64_t desktop_menu(uint8_t *out, size_t len) {
    HWND popup = FindWindowW(L"#32768", NULL);
    if (popup == NULL) return 0;
    HMENU menu = (HMENU)SendMessageW(popup, MN_GETHMENU, 0, 0);
    Text text = {out, len, 0};
    for (int i = 0; i < GetMenuItemCount(menu); i++) {
        wchar_t item[300] = {0};
        if (GetMenuState(menu, (UINT)i, MF_BYPOSITION) & MF_SEPARATOR) continue;
        GetMenuStringW(menu, (UINT)i, item, 300, MF_BYPOSITION);
        text_add(&text, item);
        text_add(&text, L"\n");
    }
    return text.len;
}

// Left, top, right and bottom in screen pixels.
void desktop_frame(int64_t window, int32_t *out, size_t len) {
    RECT r = {0};
    GetWindowRect((HWND)(intptr_t)window, &r);
    if (len >= 4) memcpy(out, (int32_t[]){r.left, r.top, r.right, r.bottom}, 4 * sizeof *out);
}

// Moves `x`, `y` from the window's content to the screen.
void desktop_to_screen(int64_t window, int32_t *x, int32_t *y) {
    POINT p = {*x, *y};
    ClientToScreen((HWND)(intptr_t)window, &p);
    *x = p.x;
    *y = p.y;
}

// The top-level window at a place on the screen.
int64_t desktop_window_at(int32_t x, int32_t y) {
    return (int64_t)(intptr_t)GetAncestor(WindowFromPoint((POINT){x, y}), GA_ROOT);
}

int32_t desktop_topmost(int64_t window) { return (GetWindowLongW((HWND)(intptr_t)window, GWL_EXSTYLE) & WS_EX_TOPMOST) != 0; }

int64_t desktop_foreground(void) { return (int64_t)(intptr_t)GetForegroundWindow(); }

// Main screen: width, height and dots per inch.
void desktop_screen(int32_t *out, size_t len) {
    if (len >= 3) memcpy(out, (int32_t[]){GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), (int32_t)GetDpiForSystem()}, 3 * sizeof *out);
}

// What a screen reader finds in the window, one name a line. With `press`, presses the first button whose
// name starts with it. Returns the bytes written, 0 when the window cannot be read or has no such button.
uint64_t desktop_read(int64_t window, const uint8_t *press, size_t press_len, uint8_t *out, size_t len) {
    Text text = {out, len, 0};
    wchar_t *wanted = wide(press, press_len);
    bool pressed = press_len == 0;
    IUIAutomation *automation = NULL;
    IUIAutomationElement *root = NULL;
    IUIAutomationCondition *any = NULL;
    IUIAutomationElementArray *all = NULL;
    int count = 0;
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (SUCCEEDED(CoCreateInstance(&CLSID_CUIAutomation, NULL, CLSCTX_INPROC_SERVER, &IID_IUIAutomation, (void **)&automation)) &&
        SUCCEEDED(IUIAutomation_ElementFromHandle(automation, (HWND)(intptr_t)window, &root)) &&
        SUCCEEDED(IUIAutomation_CreateTrueCondition(automation, &any)) &&
        SUCCEEDED(IUIAutomationElement_FindAll(root, TreeScope_Subtree, any, &all)) && all != NULL) {
        IUIAutomationElementArray_get_Length(all, &count);
    }
    for (int i = 0; i < count; i++) {
        IUIAutomationElement *item = NULL;
        BSTR name = NULL;
        if (FAILED(IUIAutomationElementArray_GetElement(all, i, &item))) continue;
        if (SUCCEEDED(IUIAutomationElement_get_CurrentName(item, &name)) && name != NULL) {
            text_add(&text, name);
            text_add(&text, L"\n");
            if (!pressed && wcsncmp(name, wanted, wcslen(wanted)) == 0) {
                IUIAutomationInvokePattern *invoke = NULL;
                if (SUCCEEDED(IUIAutomationElement_GetCurrentPatternAs(item, UIA_InvokePatternId, &IID_IUIAutomationInvokePattern, (void **)&invoke)) && invoke != NULL) {
                    pressed = SUCCEEDED(IUIAutomationInvokePattern_Invoke(invoke));
                    IUIAutomationInvokePattern_Release(invoke);
                }
            }
            SysFreeString(name);
        }
        IUIAutomationElement_Release(item);
    }
    if (all != NULL) IUIAutomationElementArray_Release(all);
    if (any != NULL) IUIAutomationCondition_Release(any);
    if (root != NULL) IUIAutomationElement_Release(root);
    if (automation != NULL) IUIAutomation_Release(automation);
    CoUninitialize();
    free(wanted);
    return pressed ? text.len : 0;
}

// ---- The tests' own windows ----------------------------------------------------------------

static HANDLE own_ready;
static HWND backdrop, target;
static volatile LONG drops;
static wchar_t dropped[1000];

static LRESULT CALLBACK own_proc(HWND window, UINT message, WPARAM w, LPARAM l) {
    if (message == WM_PAINT && window == backdrop) {
        PAINTSTRUCT paint;
        HDC dc = BeginPaint(window, &paint);
        for (int y = 0; y < 800; y += 40) {
            for (int x = 0; x < 1400; x += 40) {
                HBRUSH brush = CreateSolidBrush((x + y) / 40 % 2 ? RGB(40 + x / 10, 128, 96) : RGB(48, 56, 64));
                FillRect(dc, &(RECT){x, y, x + 40, y + 40}, brush);
                DeleteObject(brush);
            }
        }
        EndPaint(window, &paint);
        return 0;
    }
    if (message == WM_DROPFILES) {
        DragQueryFileW((HDROP)w, 0, dropped, 1000);
        DragFinish((HDROP)w);
        InterlockedIncrement(&drops);
        return 0;
    }
    return DefWindowProcW(window, message, w, l);
}

static DWORD WINAPI own_run(void *unused) {
    (void)unused;
    WNDCLASSW class = {.lpfnWndProc = own_proc, .hInstance = GetModuleHandleW(NULL), .lpszClassName = L"GrifDesktopTest", .hCursor = LoadCursorW(NULL, IDC_ARROW), .hbrBackground = GetSysColorBrush(COLOR_WINDOW)};
    RegisterClassW(&class);
    // Always on top and never focused.
    DWORD style = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
    backdrop = CreateWindowExW(style, class.lpszClassName, L"Grif test backdrop", WS_POPUP, 200, 100, 1400, 800, NULL, NULL, class.hInstance, NULL);
    target = CreateWindowExW(style | WS_EX_ACCEPTFILES, class.lpszClassName, L"Grif test drop target", WS_POPUP, 300, 200, 400, 300, NULL, NULL, class.hInstance, NULL);
    SetEvent(own_ready);
    MSG message;
    while (GetMessageW(&message, NULL, 0, 0) > 0) DispatchMessageW(&message);
    return 0;
}

// Shows or hides the checkered backdrop (0) or the window that takes files (1).
void desktop_own_window(uint32_t which, uint32_t shown) {
    if (own_ready == NULL) {
        own_ready = CreateEventW(NULL, TRUE, FALSE, NULL);
        CloseHandle(CreateThread(NULL, 0, own_run, NULL, 0, NULL));
        WaitForSingleObject(own_ready, INFINITE);
    }
    HWND window = which == 0 ? backdrop : target;
    ShowWindow(window, shown ? SW_SHOWNOACTIVATE : SW_HIDE);
    if (shown) SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
}

// How many files were dropped so far, and the last one's path.
uint32_t desktop_dropped(uint8_t *out, size_t len, uint64_t *written) {
    Text text = {out, len, 0};
    uint32_t count = (uint32_t)InterlockedCompareExchange(&drops, 0, 0);
    if (count > 0) text_add(&text, dropped);
    *written = text.len;
    return count;
}

// ---- The actual mouse and keyboard ---------------------------------------------------------

// Milliseconds since anyone last used the mouse or keyboard.
uint32_t desktop_idle(void) {
    LASTINPUTINFO last = {.cbSize = sizeof last};
    GetLastInputInfo(&last);
    return GetTickCount() - last.dwTime;
}

void desktop_pointer(int32_t *x, int32_t *y) {
    POINT p = {0};
    GetCursorPos(&p);
    *x = p.x;
    *y = p.y;
}

// Puts the pointer there and, unlike SetCursorPos alone, tells the window under it.
void desktop_move(int32_t x, int32_t y) {
    SetCursorPos(x, y);
    SendInput(1, &(INPUT){.type = INPUT_MOUSE, .mi.dwFlags = MOUSEEVENTF_MOVE}, sizeof(INPUT));
}

void desktop_button(uint32_t down) {
    SendInput(1, &(INPUT){.type = INPUT_MOUSE, .mi.dwFlags = down ? MOUSEEVENTF_LEFTDOWN : MOUSEEVENTF_LEFTUP}, sizeof(INPUT));
}

void desktop_key(uint32_t key, uint32_t down) {
    INPUT input = {.type = INPUT_KEYBOARD, .ki = {.wVk = (WORD)key, .wScan = (WORD)MapVirtualKeyW(key, MAPVK_VK_TO_VSC), .dwFlags = down ? 0 : KEYEVENTF_KEYUP}};
    SendInput(1, &input, sizeof input);
}
