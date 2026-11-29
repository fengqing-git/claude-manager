#include <errno.h>
#include <limits.h>
#include <mach-o/dyld.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#include "policy.h"

struct sandbox_params_t;
struct sandbox_profile_t { char *builtin; const uint8_t *data; size_t size; };
extern struct sandbox_params_t *sandbox_create_params(void);
extern int sandbox_set_param(struct sandbox_params_t *, const char *, const char *);
extern void sandbox_free_params(struct sandbox_params_t *);
extern struct sandbox_profile_t *sandbox_compile_string(const char *, struct sandbox_params_t *, char **);
extern int sandbox_apply(struct sandbox_profile_t *);
extern void sandbox_free_profile(struct sandbox_profile_t *);
extern void sandbox_free_error(char *);
extern int sandbox_check(pid_t, const char *, int, ...);

static int singleton_socket(char *socket_path, size_t capacity) {
  const char *directory = getenv("CM_CHROMIUM_SINGLETON_DIR");
  const char *prefix = "/private/tmp/cm-browser-";
  char actual[PATH_MAX];
  struct stat metadata;
  if (!directory || strncmp(directory, prefix, strlen(prefix)) != 0 ||
      strlen(directory) != strlen(prefix) + 32 ||
      !realpath(directory, actual) || strcmp(directory, actual) != 0 ||
      lstat(directory, &metadata) != 0 || !S_ISDIR(metadata.st_mode) ||
      (metadata.st_mode & 0777) != 0700 || metadata.st_uid != geteuid()) return -1;
  for (const char *value = directory + strlen(prefix); *value; ++value) {
    if (!((*value >= 'a' && *value <= 'f') || (*value >= '0' && *value <= '9'))) return -1;
  }
  int written = snprintf(socket_path, capacity, "%s/SingletonSocket", directory);
  return written > 0 && (size_t)written < capacity ? 0 : -1;
}

static int restrict_network(const char *socket_path, const char *core) {
  struct sandbox_params_t *parameters = sandbox_create_params();
  if (!parameters) return -1;
  if (sandbox_set_param(parameters, "CM_SINGLETON_SOCKET", socket_path) != 0 ||
      sandbox_set_param(parameters, "CM_CORE_EXECUTABLE", core) != 0) {
    sandbox_free_params(parameters);
    return -1;
  }
  char *error = NULL;
  struct sandbox_profile_t *profile = sandbox_compile_string(
      CM_BROWSER_NETWORK_ONLY CM_BROWSER_SINGLETON CM_BROWSER_MAIN_PROCESS, parameters, &error);
  if (!profile) {
    if (error) sandbox_free_error(error);
    sandbox_free_params(parameters);
    return -1;
  }
  int result = sandbox_apply(profile);
  sandbox_free_profile(profile);
  sandbox_free_params(parameters);
  return result;
}

int main(int argc, char **argv) {
  char image[PATH_MAX], actual[PATH_MAX], expected[PATH_MAX], socket_path[PATH_MAX];
  uint32_t length = sizeof(image);
  if (argc < 2 || argc > 260 || _NSGetExecutablePath(image, &length) != 0 ||
      !realpath(image, actual)) return 64;
  char *tail = strrchr(actual, '/');
  if (!tail || strcmp(tail, "/cm-browser-launcher") != 0) return 64;
  *tail = '\0';
  int written = snprintf(image, sizeof(image), "%s/../Resources/browser/Chromium.app/Contents/MacOS/Chromium", actual);
  if (written < 0 || (size_t)written >= sizeof(image) || !realpath(image, expected) ||
      !realpath(argv[1], actual) || strcmp(expected, actual) != 0) return 64;
  struct stat metadata;
  if (lstat(expected, &metadata) != 0 || !S_ISREG(metadata.st_mode) ||
      (metadata.st_mode & 0022) != 0 || sandbox_check(getpid(), NULL, 0) != 0) return 65;
  if (singleton_socket(socket_path, sizeof(socket_path)) != 0) return 65;
  if (setenv("CM_CHROMIUM_MANAGED_BROWSER", "1", 1) != 0) return 70;
  if (restrict_network(socket_path, expected) != 0 || sandbox_check(getpid(), NULL, 0) != 1) return 70;
  execv(expected, &argv[1]);
  return errno == ENOENT ? 127 : 126;
}
