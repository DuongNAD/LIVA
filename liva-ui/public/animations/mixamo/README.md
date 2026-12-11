# Mixamo animation assets

The six Mixamo FBX files are **not stored in this repository**. The repository is
public, and the Mixamo terms allow the animations to be used inside a product but
not the raw animation files to be redistributed. They were removed on 2026-12-11;
older commits still contain them.

To use them, download them with your own Adobe account from mixamo.com and copy
them into this directory (git ignores `*.fbx` here):

- `idle.fbx`
- `walk.fbx` — export the In Place variant
- `run.fbx` — export the In Place variant
- `jump.fbx`
- `wave.fbx`
- `thinking.fbx`

Download settings: FBX Binary, Without Skin, 30 FPS, Keyframe Reduction None.

The runtime retargets `mixamorig:*` rotations to the normalized VRM humanoid rig.
Every file is optional: a missing clip is logged by `VRMEngine` as `missing` and
that state keeps the procedural animation. A build made without the files (CI, a
fresh clone) therefore has no Mixamo clips; copy the files in before building if
the app should ship with them.

Do not commit VRMA clips converted from these files either: they are animation
files too.
