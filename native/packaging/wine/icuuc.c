/* For running the Windows build under Wine only: Windows 10 and later have
 * icuuc.dll, Wine does not. The program takes one function from it. */
#include <stdint.h>
__declspec(dllexport) int32_t u_strlen(const uint16_t *s) {
    int32_t n = 0;
    if (!s) return 0;
    while (s[n]) n++;
    return n;
}
