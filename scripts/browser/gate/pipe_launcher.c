// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <spawn.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;

static int descriptor(const char *text) {
  if (strcmp(text, "-") == 0) return -1;
  if (!*text || (*text == '0' && text[1])) return -2;
  for (const char *p = text; *p; ++p) {
    if (*p < '0' || *p > '9') return -2;
  }
  char *end = NULL;
  errno = 0;
  long value = strtol(text, &end, 10);
  if (errno || *end || value < 3 || value > INT_MAX) return -2;
  return (int)value;
}

int main(int argc, char **argv) {
  if (argc < 7 || strcmp(argv[5], "--") || argv[6][0] != '/') {
    fputs("Invalid private-pipe launch request\n", stderr);
    return 64;
  }
  int sources[4] = {-1, -1, -1, -1};
  for (int i = 0; i < 4; ++i) {
    int fd = descriptor(argv[i + 1]);
    if (fd == -2 || (i < 2 && fd == -1)) return 64;
    if (fd >= 0) {
      for (int j = 0; j < i; ++j) {
        if (fd == descriptor(argv[j + 1])) return 64;
      }
      sources[i] = fcntl(fd, F_DUPFD_CLOEXEC, 64);
      if (sources[i] < 0) return 74;
    }
  }
  if ((sources[2] < 0) != (sources[3] < 0)) return 64;

  posix_spawnattr_t attributes;
  posix_spawn_file_actions_t actions;
  if (posix_spawnattr_init(&attributes) ||
      posix_spawn_file_actions_init(&actions)) return 74;
  // Only these explicit pipe mappings survive into the browser image.
  int error = posix_spawnattr_setflags(&attributes, POSIX_SPAWN_CLOEXEC_DEFAULT);
  for (int i = 0; i < 4 && !error; ++i) {
    if (sources[i] >= 0) {
      error = posix_spawn_file_actions_adddup2(&actions, sources[i], i + 3);
    }
  }
  if (!error) error = posix_spawn_file_actions_adddup2(&actions, 0, 0);
  if (!error) error = posix_spawn_file_actions_adddup2(&actions, 1, 1);
  if (!error) error = posix_spawn_file_actions_adddup2(&actions, 2, 2);
  pid_t child = 0;
  if (!error) {
    error = posix_spawn(&child, argv[6], &actions, &attributes, argv + 6, environ);
  }
  posix_spawn_file_actions_destroy(&actions);
  posix_spawnattr_destroy(&attributes);
  for (int i = 0; i < 4; ++i) {
    if (sources[i] >= 0) {
      close(sources[i]);
      close(descriptor(argv[i + 1]));
    }
  }
  if (error) {
    fprintf(stderr, "Private-pipe browser spawn failed (%d)\n", error);
    return 74;
  }
  int status = 0;
  while (waitpid(child, &status, 0) < 0) {
    if (errno != EINTR) return 74;
  }
  if (WIFEXITED(status)) return WEXITSTATUS(status);
  return WIFSIGNALED(status) ? 128 + WTERMSIG(status) : 74;
}
