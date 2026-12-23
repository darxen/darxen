#include "my_application.h"

#ifdef __GLIBC__
#include <malloc.h>
#endif

// Velopack's install and update hook, in the Rust bridge (desktop.rs).
extern "C" void darxen_desktop_startup();

int main(int argc, char** argv) {
#ifdef __GLIBC__
  // By default each of Darxen's ~45 threads may get a heap of its own, and
  // each keeps tens of MB of freed frames. The Rust bridge gives free memory
  // back once decoding stops (memory.rs), but only the first heap's in full.
  mallopt(M_ARENA_MAX, 2);
#endif
  // First, before GTK or Flutter: the updater may start Darxen just to run
  // a hook, and then this exits.
  darxen_desktop_startup();
  g_autoptr(MyApplication) app = my_application_new();
  return g_application_run(G_APPLICATION(app), argc, argv);
}
