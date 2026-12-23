#ifndef ANT_CPTY_H
#define ANT_CPTY_H
#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>

/// Lanza `path` en un PTY nuevo como líder de sesión. Devuelve el pid, o -1 (errno).
pid_t ant_pty_spawn(const char *path, char *const argv[], char *const envp[],
                     const char *cwd, uint16_t rows, uint16_t cols,
                     uint16_t xpixel, uint16_t ypixel, int *master_out);
int ant_pty_resize(int fd, uint16_t rows, uint16_t cols, uint16_t xpixel, uint16_t ypixel);
/// Grupo de procesos en primer plano del terminal, o -1.
pid_t ant_pty_foreground(int fd);
/// Directorio actual de un proceso. Devuelve 0 si tuvo éxito.
int ant_process_cwd(pid_t pid, char *buf, size_t len);
/// Nombre corto de un proceso. Devuelve 0 si tuvo éxito.
int ant_process_name(pid_t pid, char *buf, size_t len);
/// Código de salida de un estado de waitpid (128+señal si murió por señal).
int ant_exit_code(int status);
#endif
