# Send an Image Update

Compare a complete host-layout image with the last image fully sent by this
connection. Send only changed RGB565 tile regions. Equal visible images write
nothing. Publish the new baseline only after every region completes.

## Errors

Report invalid dimensions, a region conversion or bounds error, serial I/O
failure or timeout. After any failed region this instance refuses further
images: discard it and perform a fresh identification on a new connection. It
never resumes the remainder of an interrupted bitmap.
