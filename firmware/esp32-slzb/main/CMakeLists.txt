# Modified for Zigbee Fabric by kricha in 2026.
idf_component_register(
    SRCS "esp_ziggurat_host.c" "durable_state.c" "secure_zloe.c"
         "secure_zloe_crypto.c" "secure_zloe_codec.c" "management.c" "peer_rebind.c"
         "owner.c" "ethernet_update.c"
    INCLUDE_DIRS "."
    PRIV_REQUIRES openthread nvs_flash esp_event esp_netif esp_eth lwip vfs freertos mbedtls esp_http_server bootloader_support spi_flash esp_psram app_update esp_timer
)

if(NOT "${FABRIC_OWNER_KEY}" STREQUAL "")
    string(LENGTH "${FABRIC_OWNER_KEY}" key_length)
    if(NOT "$ENV{SLZB_BOARD_U}" STREQUAL "1" OR NOT key_length EQUAL 130 OR NOT FABRIC_OWNER_KEY MATCHES "^04[0-9a-f]+$")
        message(FATAL_ERROR "Expected an uncompressed P-256 public key for SLZB U")
    endif()
    target_compile_definitions(${COMPONENT_LIB} PRIVATE FABRIC_OWNER_KEY="${FABRIC_OWNER_KEY}")
endif()

if(NOT "${FABRIC_RELEASE_KEY}" STREQUAL "")
    target_compile_definitions(${COMPONENT_LIB} PRIVATE
        FABRIC_RELEASE_KEY="${FABRIC_RELEASE_KEY}" FABRIC_RELEASE_BUILD="${FABRIC_RELEASE_BUILD}")
endif()

if(FABRIC_MG24_OTA)
    if(NOT FABRIC_PUBLIC_AP OR "${FABRIC_OWNER_KEY}" STREQUAL "")
        message(FATAL_ERROR "MG24 OTA requires an owner-pinned public U build")
    endif()
    target_compile_definitions(${COMPONENT_LIB} PRIVATE FABRIC_MG24_OTA=1)
    target_include_directories(${COMPONENT_LIB} PRIVATE "${CMAKE_BINARY_DIR}")
    target_sources(${COMPONENT_LIB} PRIVATE mg24.c mg24_uart.c)
endif()

if(FABRIC_PUBLIC_AP)
    set(ap_crate "experiments/esp-public")
    set(ap_lib "libesp_public.a")
else()
    set(ap_crate "crates/ziggurat-ot")
    set(ap_lib "libziggurat_ot.a")
endif()
add_prebuilt_library(ziggurat_ot
    "${CMAKE_CURRENT_LIST_DIR}/../../../${ap_crate}/target/$ENV{ZIGGURAT_RUST_TARGET}/release/${ap_lib}")
target_link_libraries(${COMPONENT_LIB} PUBLIC ziggurat_ot)
# These callbacks are referenced only from the prebuilt Rust archive, which is
# linked after libmain.a. Force their object into the final link so archive order
# cannot discard the durable-state backend.
target_link_options(${COMPONENT_LIB} INTERFACE
    "-Wl,-u,ziggurat_platform_state_read"
    "-Wl,-u,ziggurat_platform_state_write")
