# hibernator

`hibernator` is a small background program for macOS, controlled from the terminal. It watches the apps you list and the memory they compete for.

This version only watches. It decides when it would act, explains why, and changes no other app.

Building on a Mac needs the Xcode command line tools. The `libproc` crate generates bindings from the macOS SDK.
