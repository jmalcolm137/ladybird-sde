# libyuv's CMake project installs its library and headers but no package
# configuration. CameraServer asks for the CONFIG package, so provide it here.
set(libyuv_FOUND TRUE)

if(NOT TARGET yuv)
    add_library(yuv SHARED IMPORTED)
    set_target_properties(yuv PROPERTIES
        IMPORTED_LOCATION "/app/lib/libyuv.so"
        INTERFACE_INCLUDE_DIRECTORIES "/app/include")
endif()
