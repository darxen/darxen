#include "my_application.h"

// Velopack's install and update hook, in the Rust bridge (desktop.rs).
extern "C" void darxen_desktop_startup();

int main(int argc, char** argv) {
  // First, before GTK or Flutter: the updater may start Darxen just to run
  // a hook, and then this exits.
  darxen_desktop_startup();
  g_autoptr(MyApplication) app = my_application_new();
  return g_application_run(G_APPLICATION(app), argc, argv);
}
