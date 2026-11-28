FROM caddy:2-builder AS builder
RUN xcaddy build --with github.com/caddy-dns/vercel@90ab6e6ed7835757bc5caf78168456c461d54b74

FROM caddy:2
COPY --from=builder /usr/bin/caddy /usr/bin/caddy
