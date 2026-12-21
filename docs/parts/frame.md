# Frame builder (`atlas_frame`, `atlas_engine`)

`Frame` is a fixed array of up to 32 `DrawPacket`s (pipeline key, ≤128 bytes
of push constants, vertex count). Parts append packets; `Engine::render`
executes them. Building a frame performs no heap allocation and no Vulkan
call, so its cost is known before submission.

- `Features`: which parts are on.
- `PipelineKey`: shader id + specialization constants. Keys are normalised so
  settings of disabled parts cannot create pipelines.
- Pipeline cache: 32 entries, least-recently-used eviction that never evicts a
  pipeline used by the frame being recorded.
- `adaptive::Adaptive`: tier controller with dead band and exponential
  backoff; deterministic.

## Budget (asserted)

200 consecutive frames with a moving camera: 0 heap allocations, 0 pipelines
created, 80 bytes sent per frame.

## Known flaws

- One render pass, one colour target, screen-covering draws only. Vertex and
  index buffers, descriptor sets, depth, and multi-pass frames (with subpass
  input attachments to stay on-tile) come with the first mesh part.
- The engine is headless and synchronous: each frame is waited for and read
  back. Pipeline eviction relies on that; the windowed path needs deferred
  destruction.
- The adaptive controller is not connected to real frame timing yet, and
  resolution scaling is not an axis yet.
- The pipeline for a new key is compiled on the render thread the first time
  it is used (a visible hitch on a real device). Needs warm-up at load and/or
  background compilation.
- GPU time is measured as submit-to-fence wall time, not with timestamp
  queries.
