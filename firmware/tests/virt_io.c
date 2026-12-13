// Newlib hooks for tests/render_faces.c on QEMU virt only. No board I/O.
#include <reent.h>
#include <stdint.h>
#include <string.h>
#include <sys/stat.h>

struct _reent *__getreent(void) { return _impure_ptr; }

void *_sbrk(int len)
{
    static uintptr_t heap = 0x82000000;
    uintptr_t old = heap;
    if ((int64_t)heap + len > 0x83000000 || (int64_t)heap + len < 0x82000000) return (void *)-1;
    heap += len;
    return (void *)old;
}

int _close(int fd) { return -1; }
int _isatty(int fd) { return 1; }
int _fstat(int fd, struct stat *s) { s->st_mode = S_IFCHR; return 0; }
int _lseek(int fd, int pos, int dir) { return 0; }
int _read(int fd, char *p, int n) { return 0; }
void _exit(int x) { for (;;) {} }
int _kill(int pid, int sig) { return 0; }
int _getpid(void) { return 1; }

int _write(int fd, const char *p, int size)
{
    static uintptr_t out = 0x83000000;
    if (fd == 1) {
        if (size < 0 || (uint32_t)size > 0x90000000 - out) return -1;
        memcpy((void *)out, p, size);
        out += size;
    } else {
        for (int i = 0; i < size; i++) *(volatile unsigned char *)0x10000000 = p[i];
    }
    return size;
}
