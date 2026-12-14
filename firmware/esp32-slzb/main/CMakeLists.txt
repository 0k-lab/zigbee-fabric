# Modified for Zigbee Fabric by kricha in 2026.
idf_component_register(
    SRCS "esp_ziggurat_host.c" "durable_state.c" "secure_zloe.c"
         "secure_zloe_crypto.c" "secure_zloe_codec.c" "management.c"
    INCLUDE_DIRS "."
    PRIV_REQUIRES openthread nvs_flash esp_event esp_netif esp_eth vfs freertos mbedtls esp_http_server bootloader_support spi_flash esp_psram
)

add_prebuilt_library(ziggurat_ot
    "${CMAKE_CURRENT_LIST_DIR}/../../../crates/ziggurat-ot/target/$ENV{ZIGGURAT_RUST_TARGET}/release/libziggurat_ot.a")
target_link_libraries(${COMPONENT_LIB} PUBLIC ziggurat_ot)
# These callbacks are referenced only from the prebuilt Rust archive, which is
# linked after libmain.a. Force their object into the final link so archive order
# cannot discard the durable-state backend.
target_link_options(${COMPONENT_LIB} INTERFACE
    "-Wl,-u,ziggurat_platform_state_read"
    "-Wl,-u,ziggurat_platform_state_write")
