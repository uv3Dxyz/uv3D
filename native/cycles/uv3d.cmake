# Included at the end of Cycles' src/app/CMakeLists.txt by build/sdk.rs.
# Use the exact same headers, definitions and library set as the Cycles host.
add_library(uv3d_cycles SHARED "${CMAKE_CURRENT_LIST_DIR}/bridge.cpp")
target_link_libraries(uv3d_cycles PRIVATE ${LIB})
if(WITH_CYCLES_DEVICE_HIPRT)
  # Standalone Cycles adds third_party after src. Its hipew target lists
  # the SDK as a source directory but needs it on the compiler search path.
  cmake_language(DEFER DIRECTORY "${CMAKE_SOURCE_DIR}"
    CALL target_include_directories extern_hipew PRIVATE "${HIPRT_INCLUDE_DIR}")
endif()
install(TARGETS uv3d_cycles RUNTIME DESTINATION . LIBRARY DESTINATION .)
