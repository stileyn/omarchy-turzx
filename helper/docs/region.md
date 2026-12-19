# Bitmap Region

Send one rectangle from a complete host-layout frame using Revision A. Bitmap
end coordinates are inclusive. The header is separate from row-major,
little-endian RGB565 pixels; payload chunks use the panel width times eight.
The method waits for output completion. Mounting rotation belongs to the panel.

## Errors

Return an error before writing when image dimensions do not match the panel,
coordinates or sizes cannot be represented, or the rectangle is empty or outside
the panel's ten-bit coordinate range. Report serial I/O failures, one second
without write progress, the six-second operation deadline or a failed drain.
