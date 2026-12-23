/* For running the Windows build under Wine only: whether this system
 * refuses a second named pipe made with FILE_FLAG_FIRST_PIPE_INSTANCE
 * while the first is open, as Windows documents (ERROR_ACCESS_DENIED).
 * Rune's single instance rests on that refusal; Wine 9 makes the second.
 * Prints "refused" or "made" (windows-use.sh, tests/wine.rs). */
#include <windows.h>
#include <stdio.h>

int main(void) {
    wchar_t name[64];
    swprintf(name, 64, L"\\\\.\\pipe\\schatter-first-pipe-%lu", GetCurrentProcessId());
    DWORD open = PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE;
    HANDLE first = CreateNamedPipeW(name, open, 0, PIPE_UNLIMITED_INSTANCES, 16, 16, 0, NULL);
    if (first == INVALID_HANDLE_VALUE) {
        puts("none");
        return 1;
    }
    HANDLE second = CreateNamedPipeW(name, open, 0, PIPE_UNLIMITED_INSTANCES, 16, 16, 0, NULL);
    DWORD error = GetLastError();
    puts(second == INVALID_HANDLE_VALUE && error == ERROR_ACCESS_DENIED ? "refused" : "made");
    if (second != INVALID_HANDLE_VALUE) CloseHandle(second);
    CloseHandle(first);
    return 0;
}
