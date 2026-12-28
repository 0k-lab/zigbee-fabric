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
    "-DOPENTHREAD_CONFIG_LINK_RAW_ENABLE=1" APPEND)
idf_build_set_property(COMPILE_DEFINITIONS
    "-DOPENTHREAD_RADIO=0" APPEND)

if(NOT "${FABRIC_RELEASE_KEY}" STREQUAL "" OR NOT "${FABRIC_RELEASE_BUILD}" STREQUAL "")
    string(LENGTH "${FABRIC_RELEASE_KEY}" pin_length)
    string(LENGTH "${FABRIC_RELEASE_BUILD}" build_length)
    if(NOT FABRIC_PUBLIC_AP OR NOT "${FABRIC_OWNER_KEY}" STREQUAL "" OR FABRIC_MG24_OTA
       OR NOT pin_length EQUAL 130 OR NOT FABRIC_RELEASE_KEY MATCHES "^04[0-9a-f]+$"
       OR NOT build_length EQUAL 8 OR NOT FABRIC_RELEASE_BUILD MATCHES "^[0-9]+$"
       OR FABRIC_RELEASE_BUILD STREQUAL "00000000")
        message(FATAL_ERROR "Release requires u-public, a P-256 pin, eight-digit build number and no owner or MG24 inputs")
    endif()
    set(PROJECT_VER "zbf-u-${FABRIC_RELEASE_BUILD}")
endif()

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
