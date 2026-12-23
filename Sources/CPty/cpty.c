#include "cpty.h"
#include <errno.h>
#include <fcntl.h>
#include <libproc.h>
#include <signal.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>
#include <util.h>

pid_t ant_pty_spawn(const char *path, char *const argv[], char *const envp[],
                     const char *cwd, uint16_t rows, uint16_t cols,
                     uint16_t xpixel, uint16_t ypixel, int *master_out) {
    struct winsize ws = {.ws_row = rows, .ws_col = cols, .ws_xpixel = xpixel, .ws_ypixel = ypixel};
    int maxfd = getdtablesize();
    if (maxfd > 4096) maxfd = 4096;
    int master = -1;
    pid_t pid = forkpty(&master, NULL, NULL, &ws);
    if (pid < 0) return -1;
    if (pid == 0) {
        // Hijo: solo funciones async-signal-safe hasta execve.
        struct termios t;
        if (tcgetattr(0, &t) == 0) {
            t.c_iflag |= IUTF8;
            tcsetattr(0, TCSANOW, &t);
        }
        for (int s = 1; s < NSIG; s++) signal(s, SIG_DFL);
        sigset_t none;
        sigemptyset(&none);
        sigprocmask(SIG_SETMASK, &none, NULL);
        for (int fd = 3; fd < maxfd; fd++) close(fd);
        if (cwd && cwd[0]) (void)chdir(cwd);
        execve(path, argv, envp);
        static const char msg[] = "antTerm: no se pudo ejecutar el shell\r\n";
        (void)write(2, msg, sizeof msg - 1);
        _exit(127);
    }
    fcntl(master, F_SETFD, FD_CLOEXEC);
    *master_out = master;
    return pid;
}

int ant_pty_resize(int fd, uint16_t rows, uint16_t cols, uint16_t xpixel, uint16_t ypixel) {
    struct winsize ws = {.ws_row = rows, .ws_col = cols, .ws_xpixel = xpixel, .ws_ypixel = ypixel};
    return ioctl(fd, TIOCSWINSZ, &ws);
}

pid_t ant_pty_foreground(int fd) { return tcgetpgrp(fd); }

int ant_process_cwd(pid_t pid, char *buf, size_t len) {
    struct proc_vnodepathinfo info;
    int n = proc_pidinfo(pid, PROC_PIDVNODEPATHINFO, 0, &info, sizeof info);
    if (n < (int)sizeof info) return -1;
    strlcpy(buf, info.pvi_cdir.vip_path, len);
    return 0;
}

int ant_process_name(pid_t pid, char *buf, size_t len) {
    return proc_name(pid, buf, (uint32_t)len) > 0 ? 0 : -1;
}

int ant_exit_code(int status) {
    if (WIFEXITED(status)) return WEXITSTATUS(status);
    if (WIFSIGNALED(status)) return 128 + WTERMSIG(status);
    return -1;
}
