# Changed Regions

Compare the current frame with the last completed frame after RGB565
quantization. Return changed tile rectangles, their total pixel count and
whether the update must cover the whole frame. A missing or differently sized
previous frame requires a full update; equal visible pixels require no update.

## Errors

Return an error when frame dimensions or tile coordinates cannot be represented
by the host's index and rectangle types.
