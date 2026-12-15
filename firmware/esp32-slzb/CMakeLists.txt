cmake_minimum_required(VERSION 3.16)

set(EXTRA_COMPONENT_DIRS "${CMAKE_CURRENT_LIST_DIR}/components")

include($ENV{IDF_PATH}/tools/cmake/project.cmake)

idf_build_set_property(COMPILE_OPTIONS
    "-I${CMAKE_CURRENT_LIST_DIR}/../../crates/ziggurat-ot/include" APPEND)
idf_build_set_property(COMPILE_OPTIONS
    "-I${CMAKE_CURRENT_LIST_DIR}/../glue" APPEND)
idf_build_set_property(COMPILE_DEFINITIONS
    "-DZIGGURAT_ZLOE=1" APPEND)
idf_build_set_property(COMPILE_DEFINITIONS
    "-DZIGGURAT_LOCAL_HOST=1" APPEND)
idf_build_set_property(COMPILE_DEFINITIONS
    "-DOPENTHREAD_CONFIG_LINK_RAW_ENABLE=1" APPEND)
idf_build_set_property(COMPILE_DEFINITIONS
    "-DOPENTHREAD_RADIO=0" APPEND)

if(FABRIC_PUBLIC_AP)
    if(NOT "$ENV{SLZB_BOARD_U}" STREQUAL "1")
        message(FATAL_ERROR "Public AP requires the ESP32-S3 U profile")
    endif()
    idf_build_set_property(COMPILE_DEFINITIONS "-DZIGGURAT_PUBLIC_PHY=1" APPEND)
endif()

if("$ENV{SLZB_BOARD_U}" STREQUAL "1")
    idf_build_set_property(COMPILE_DEFINITIONS "-DSLZB_BOARD_U=1" APPEND)
    project(ziggurat_slzb_esp32s3_u)
else()
    idf_build_set_property(COMPILE_DEFINITIONS "-DSLZB_BOARD_U=0" APPEND)
    project(ziggurat_slzb_esp32_non_u)
endif()
