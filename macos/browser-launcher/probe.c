#include <arpa/inet.h>
#include <dns_sd.h>
#include <errno.h>
#include <fcntl.h>
#include <netdb.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

extern int sandbox_check(pid_t, const char *, int, ...);
extern char **environ;

static int attempt(int family, int type, int port) {
  int descriptor = socket(family, type, 0), result;
  if (descriptor < 0) return errno;
  struct sockaddr_in v4 = { .sin_len = sizeof(v4), .sin_family = AF_INET,
    .sin_port = htons(port), .sin_addr.s_addr = htonl(INADDR_LOOPBACK) };
  struct sockaddr_in6 v6 = { .sin6_len = sizeof(v6), .sin6_family = AF_INET6,
    .sin6_port = htons(port), .sin6_addr = IN6ADDR_LOOPBACK_INIT };
  struct sockaddr *address = family == AF_INET ? (void *)&v4 : (void *)&v6;
  socklen_t size = family == AF_INET ? sizeof(v4) : sizeof(v6);
  if (type == SOCK_STREAM) result = connect(descriptor, address, size);
  else result = (int)sendto(descriptor, "cm-probe", 8, 0, address, size);
  int error = result < 0 ? errno : 0;
  close(descriptor);
  return error;
}

static int unix_socket(const char *path, int connecting) {
  int descriptor = socket(AF_UNIX, SOCK_STREAM, 0);
  if (descriptor < 0) return errno;
  struct sockaddr_un address = {.sun_family = AF_UNIX};
  if (strlen(path) >= sizeof(address.sun_path)) { close(descriptor); return ENAMETOOLONG; }
  strcpy(address.sun_path, path);
  int result = connecting ? connect(descriptor, (struct sockaddr *)&address, sizeof(address))
                          : bind(descriptor, (struct sockaddr *)&address, sizeof(address));
  int error = result < 0 ? errno : 0;
  if (result == 0 && !connecting && listen(descriptor, 1) < 0) error = errno;
  close(descriptor);
  if (!connecting && result == 0) unlink(path);
  return error;
}

int main(int argc, char **argv) {
  if (argc != 8) return 64;
  int tcp4 = attempt(AF_INET, SOCK_STREAM, atoi(argv[1]));
  int tcp6 = attempt(AF_INET6, SOCK_STREAM, atoi(argv[2]));
  int udp4 = attempt(AF_INET, SOCK_DGRAM, atoi(argv[3]));
  int udp6 = attempt(AF_INET6, SOCK_DGRAM, atoi(argv[4]));
  int pair[2], local = socketpair(AF_UNIX, SOCK_STREAM, 0, pair);
  if (local == 0) {
    char value;
    local = write(pair[0], "x", 1) == 1 && read(pair[1], &value, 1) == 1 && value == 'x' ? 0 : -1;
    close(pair[0]); close(pair[1]);
  }
  char allowed[104], other[104];
  const char *directory = getenv("CM_CHROMIUM_SINGLETON_DIR");
  if (!directory || snprintf(allowed, sizeof(allowed), "%s/SingletonSocket", directory) >= (int)sizeof(allowed) ||
      snprintf(other, sizeof(other), "%s/OtherSocket", directory) >= (int)sizeof(other)) return 64;
  int singleton_bind = unix_socket(allowed, 0);
  int other_bind = unix_socket(other, 0);
  int other_connect = unix_socket(argv[6], 1);
  pid_t forked = fork();
  int direct_fork = forked < 0 ? errno : 0;
  if (forked == 0) _exit(0);
  if (forked > 0) waitpid(forked, NULL, 0);
  pid_t spawned;
  char *spawn_arguments[] = {"/usr/bin/true", NULL};
  int direct_spawn = posix_spawn(&spawned, spawn_arguments[0], NULL, NULL, spawn_arguments, environ);
  if (direct_spawn == 0) waitpid(spawned, NULL, 0);
  int inherited = atoi(argv[7]);
  char response[2];
  int inherited_unix = write(inherited, "probe", 5) == 5 && read(inherited, response, 2) == 2 &&
      response[0] == 'o' && response[1] == 'k' ? 0 : -1;
  DNSServiceRef reference = NULL;
  DNSServiceErrorType dns = DNSServiceCreateConnection(&reference);
  if (reference) DNSServiceRefDeallocate(reference);
  struct addrinfo *addresses = NULL;
  int resolver = getaddrinfo("example.com", "443", NULL, &addresses);
  if (addresses) freeaddrinfo(addresses);
  int sandboxed = sandbox_check(getpid(), NULL, 0);
  int network_denied = sandbox_check(getpid(), "network-outbound", 0);
  int file_write_denied = sandbox_check(getpid(), "file-write-data", 1, argv[5]);
  int file = open(argv[5], O_WRONLY | O_APPEND | O_NOFOLLOW);
  int file_write_errno = file < 0 ? errno : 0;
  if (file >= 0) { if (write(file, "probe", 5) != 5) file_write_errno = errno; close(file); }
  printf("{\"tcp4\":%d,\"tcp6\":%d,\"udp4\":%d,\"udp6\":%d,\"unix\":%d,\"inherited_unix\":%d,\"singleton_bind\":%d,\"other_bind\":%d,\"other_connect\":%d,\"direct_fork\":%d,\"direct_spawn\":%d,\"dns_service\":%d,\"resolver\":%d,\"sandboxed\":%d,\"network_denied\":%d,\"file_write_denied\":%d,\"file_write_errno\":%d}\n",
    tcp4, tcp6, udp4, udp6, local, inherited_unix, singleton_bind, other_bind, other_connect, direct_fork, direct_spawn, dns, resolver, sandboxed, network_denied, file_write_denied, file_write_errno);
  return 0;
}
