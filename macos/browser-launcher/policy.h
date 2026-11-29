#ifndef CM_BROWSER_NETWORK_POLICY_H
#define CM_BROWSER_NETWORK_POLICY_H

#define CM_BROWSER_NETWORK_DENY \
  "(deny network-bind)\n" \
  "(deny network-inbound)\n" \
  "(deny network-outbound)\n" \
  "(deny network-outbound (remote tcp) (remote udp))\n" \
  "(deny network-bind network-inbound (local tcp) (local udp))\n" \
  "(deny network-outbound (control-name \"com.apple.netsrc\") " \
  "(literal \"/private/var/run/mDNSResponder\") " \
  "(literal \"/var/run/mDNSResponder\"))\n" \
  "(deny mach-lookup " \
  "(global-name \"com.apple.dnssd.service\") " \
  "(global-name \"com.apple.mDNSResponder.control\") " \
  "(global-name \"com.apple.mDNSResponder.log_utility\") " \
  "(global-name \"com.apple.nsurlsessiond\") " \
  "(global-name \"com.apple.nsurlsessiond-launchondemand\"))\n"

#define CM_BROWSER_NETWORK_ONLY "(version 1)\n(allow default)\n" CM_BROWSER_NETWORK_DENY

#define CM_BROWSER_SINGLETON \
  "(allow network-bind network-inbound " \
  "(local unix-socket (literal (param \"CM_SINGLETON_SOCKET\"))))\n"

#define CM_BROWSER_MAIN_PROCESS \
  "(deny process-fork)\n" \
  "(deny process-exec)\n" \
  "(allow process-exec (literal (param \"CM_CORE_EXECUTABLE\")))\n"

#endif
