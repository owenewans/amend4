# vello_encoding

Part of [Vello](https://github.com/linebender/vello) by the Vello authors, version 0.11.0, under the [Apache 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT)

What amend4 changed

- the buffers a scene is worked out in are as big as the scene needs, in `src/config.rs`. They used to be big enough for anything, which took about 170 MB of video memory from the first round shape on
