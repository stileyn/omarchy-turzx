# Stream Live Readings

Run the built-in Omarchy theme for an active local display session. USB and
logind subscriptions control connection attempts; no sensors are sampled while
the device is absent, ambiguous, inactive, sleeping or awaiting access. One
worker owns the tty, with one replaceable waiting frame. SIGINT or SIGTERM
stops the stream and releases the port. No profile is saved.

## Errors

Reject invalid brightness, resource files or session identifiers before starting
output. Report event subscription, rendering and worker failures. Transient
serial failures retry after 1, 2, 4 and at most 8 seconds; access denial and an
unsupported HELLO wait for a new USB or session event. Every successful
reconnection identifies the panel and sends the latest complete image.
