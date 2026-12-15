#include <flutter/dart_project.h>
#include <flutter/flutter_view_controller.h>
#include <windows.h>

#include <string>

#include "flutter_window.h"
#include "utils.h"

namespace {

// Runs Velopack's install and update hook from the Rust bridge
// (desktop.rs), which the installer relies on: it starts Darxen with a hook
// argument and expects it to exit without a window. Here the bridge is only
// a DLL next to the executable, so it's looked up at run time. If that
// fails, Darxen starts without updates.
void RunDesktopStartup() {
  wchar_t exe[MAX_PATH];
  DWORD length = ::GetModuleFileNameW(nullptr, exe, MAX_PATH);
  if (length == 0 || length == MAX_PATH) {
    return;
  }
  std::wstring dll(exe, length);
  dll = dll.substr(0, dll.find_last_of(L'\\') + 1) + L"darxen_bridge.dll";
  HMODULE bridge = ::LoadLibraryW(dll.c_str());
  if (bridge == nullptr) {
    return;
  }
  using Startup = void (*)();
  auto startup = reinterpret_cast<Startup>(
      ::GetProcAddress(bridge, "darxen_desktop_startup"));
  if (startup != nullptr) {
    startup();
  }
}

}  // namespace

int APIENTRY wWinMain(_In_ HINSTANCE instance, _In_opt_ HINSTANCE prev,
                      _In_ wchar_t *command_line, _In_ int show_command) {
  // First, before a console, COM or a window.
  RunDesktopStartup();

  // Attach to console when present (e.g., 'flutter run') or create a
  // new console when running with a debugger.
  if (!::AttachConsole(ATTACH_PARENT_PROCESS) && ::IsDebuggerPresent()) {
    CreateAndAttachConsole();
  }

  // Initialize COM, so that it is available for use in the library and/or
  // plugins.
  ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  flutter::DartProject project(L"data");

  std::vector<std::string> command_line_arguments =
      GetCommandLineArguments();

  project.set_dart_entrypoint_arguments(std::move(command_line_arguments));

  FlutterWindow window(project);
  Win32Window::Point origin(10, 10);
  Win32Window::Size size(1280, 720);
  if (!window.Create(L"Darxen", origin, size)) {
    return EXIT_FAILURE;
  }
  window.SetQuitOnClose(true);

  ::MSG msg;
  while (::GetMessage(&msg, nullptr, 0, 0)) {
    ::TranslateMessage(&msg);
    ::DispatchMessage(&msg);
  }

  ::CoUninitialize();
  return EXIT_SUCCESS;
}
