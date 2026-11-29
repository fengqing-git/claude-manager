-- A proxy speaks one of the protocols the bundled Xray-core runs; only SOCKS5 is dialed by the
-- network gateway itself. `detail` is a short, secret-free description of the transport, such
-- as 'REALITY · TCP'. A hidden proxy's row stays SOCKS5 without a detail: even its protocol
-- would say something about it.
ALTER TABLE proxies ADD COLUMN protocol TEXT NOT NULL DEFAULT 'socks5'
  CHECK (protocol IN ('socks5', 'http', 'shadowsocks', 'vmess', 'vless', 'trojan', 'hysteria2',
    'wireguard')
    AND (hidden = 0 OR protocol = 'socks5'));

ALTER TABLE proxies ADD COLUMN detail TEXT
  CHECK (detail IS NULL OR (hidden = 0 AND length(detail) BETWEEN 1 AND 64));
