// Modified for Zigbee Fabric by kricha in 2026.
/* Autonomous Ziggurat host for SMLIGHT SLZB-06Mg24 board profiles. */

#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#include "bootloader_random.h"
#include "esp_eth.h"
#include "esp_eth_mac.h"
#if SLZB_BOARD_U
#include "esp_eth_mac_spi.h"
#include "esp_flash.h"
#include "esp_psram.h"
#include "driver/spi_master.h"
#else
#include "esp_eth_mac_esp.h"
#endif
#include "esp_eth_netif_glue.h"
#include "esp_eth_phy.h"
#include "esp_event.h"
#include "esp_log.h"
#include "esp_mac.h"
#include "esp_netif.h"
#include "esp_openthread.h"
#include "esp_openthread_lock.h"
#include "esp_vfs_eventfd.h"
#include "driver/gpio.h"
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "nvs_flash.h"

#include <openthread/platform/radio.h>
#include "esp_ot_config.h"
#include "ziggurat.h"
#include "ziggurat_glue.h"
#include "secure_zloe.h"
#include "management.h"
#ifdef FABRIC_MG24_OTA
#include "mg24.h"
#include "esp_app_desc.h"
#include "esp_system.h"
#endif

#if CONFIG_OPENTHREAD_RX_ON_WHEN_IDLE
#error "MG24 RCP lacks optional RxOnWhenIdle capability. Regenerate sdkconfig."
#endif

#define CONTROL_DEPTH 16
#define CONTROL_FRAME_MAX 512

typedef struct {
    uint16_t len;
    uint8_t data[CONTROL_FRAME_MAX];
} control_frame_t;

static const char *TAG = "ziggurat-host";
static QueueHandle_t s_control_out;

QueueHandle_t ziggurat_control_queue(void)
{
    return s_control_out;
}

bool ziggurat_platform_host_send(const uint8_t *data, size_t len)
{
    // HTTP is request/response only. Unsolicited notifications must not fill
    // the queue while there is no client, blocking the next control response.
    if (len >= 3 && (data[1] & 3u) == 3) {
        return true;
    }
    if (s_control_out == NULL || len > CONTROL_FRAME_MAX) {
        return false;
    }
    control_frame_t frame = {.len = (uint16_t)len};
    memcpy(frame.data, data, len);
    return xQueueSend(s_control_out, &frame, 0) == pdTRUE;
}

bool ziggurat_platform_zloe_send(const ziggurat_zloe_addr_t *to,
                                 const uint8_t *data, size_t len)
{
    return secure_zloe_send(to, data, len);
}

void ziggurat_platform_zloe_netinfo(const uint8_t *data, size_t len)
{
    ESP_LOGI(TAG, "received coordinator network info (%u bytes)", (unsigned)len);
    (void)data;
}

static esp_eth_handle_t start_ethernet(void)
{
    eth_mac_config_t mac_config = ETH_MAC_DEFAULT_CONFIG();
    eth_phy_config_t phy_config = ETH_PHY_DEFAULT_CONFIG();
#if SLZB_BOARD_U
    spi_bus_config_t bus_config = {
        .miso_io_num = 41,
        .mosi_io_num = 39,
        .sclk_io_num = 42,
        .quadwp_io_num = -1,
        .quadhd_io_num = -1,
    };
    ESP_ERROR_CHECK(spi_bus_initialize(SPI2_HOST, &bus_config, SPI_DMA_CH_AUTO));
    esp_err_t isr = gpio_install_isr_service(0);
    if (isr != ESP_OK && isr != ESP_ERR_INVALID_STATE) {
        ESP_ERROR_CHECK(isr);
    }

    spi_device_interface_config_t spi_config = {
        .mode = 0,
        .clock_speed_hz = 20 * 1000 * 1000,
        .queue_size = 20,
        .spics_io_num = 2,
    };
    eth_w5500_config_t w5500_config =
        ETH_W5500_DEFAULT_CONFIG(SPI2_HOST, &spi_config);
    w5500_config.int_gpio_num = 38;
    phy_config.phy_addr = 1;
    phy_config.reset_gpio_num = 40;

    esp_eth_mac_t *mac = esp_eth_mac_new_w5500(&w5500_config, &mac_config);
    esp_eth_phy_t *phy = esp_eth_phy_new_w5500(&phy_config);
#else
    eth_esp32_emac_config_t emac_config = ETH_ESP32_EMAC_DEFAULT_CONFIG();

    /* Verified board profile: LAN8720A, PHY address 1, MDC 23, MDIO 18,
     * external 50 MHz RMII clock on GPIO0. GPIO16 controls PHY power on the
     * public profile; reset is not separately routed. */
    gpio_config_t board_outputs = {
        .pin_bit_mask = BIT64(4) | BIT64(16),
        .mode = GPIO_MODE_OUTPUT,
    };
    ESP_ERROR_CHECK(gpio_config(&board_outputs));
    ESP_ERROR_CHECK(gpio_set_level(4, 0));  /* LAN path, not USB path. */
    ESP_ERROR_CHECK(gpio_set_level(16, 1)); /* LAN8720 power enable. */

    phy_config.phy_addr = 1;
    phy_config.reset_gpio_num = -1;
    emac_config.smi_gpio.mdc_num = 23;
    emac_config.smi_gpio.mdio_num = 18;

    esp_eth_mac_t *mac = esp_eth_mac_new_esp32(&emac_config, &mac_config);
    esp_eth_phy_t *phy = esp_eth_phy_new_lan87xx(&phy_config);
#endif
    if (mac == NULL || phy == NULL) {
        ESP_LOGE(TAG, "failed to allocate Ethernet MAC/PHY");
        abort();
    }

    esp_eth_config_t eth_config = ETH_DEFAULT_CONFIG(mac, phy);
    esp_eth_handle_t handle = NULL;
    ESP_ERROR_CHECK(esp_eth_driver_install(&eth_config, &handle));
#if SLZB_BOARD_U
    // A bare W5500 has no factory Ethernet address of its own.
    uint8_t eth_addr[6];
    ESP_ERROR_CHECK(esp_read_mac(eth_addr, ESP_MAC_ETH));
    ESP_ERROR_CHECK(esp_eth_ioctl(handle, ETH_CMD_S_MAC_ADDR, eth_addr));
#endif

    esp_netif_config_t netif_config = ESP_NETIF_DEFAULT_ETH();
    esp_netif_t *netif = esp_netif_new(&netif_config);
    ESP_ERROR_CHECK(esp_netif_attach(netif, esp_eth_new_netif_glue(handle)));
    ESP_ERROR_CHECK(esp_eth_start(handle));
    return handle;
}

void app_main(void)
{
    esp_vfs_eventfd_config_t eventfd_config = {.max_fds = 4};

#if SLZB_BOARD_U
    uint32_t flash_bytes = 0;
    ESP_ERROR_CHECK(esp_flash_get_physical_size(NULL, &flash_bytes));
    size_t psram_bytes = esp_psram_get_size();
    ESP_LOGI(TAG, "flash=%lu PSRAM=%zu", (unsigned long)flash_bytes, psram_bytes);
    if (flash_bytes != 16u * 1024 * 1024 || psram_bytes != 2u * 1024 * 1024) {
        ESP_LOGE(TAG, "Unexpected U memory profile, stopping before Zigbee startup");
        return;
    }
#endif
    // Ethernet-only bench. Reserve SAR ADC for RNG entropy while running.
    // Disable it before any future Wi-Fi, Bluetooth, ADC or I2S use.
    bootloader_random_enable();
    // Never discard keys, replay state or counter leases on storage errors.
    ESP_ERROR_CHECK(nvs_flash_init());
    ESP_ERROR_CHECK(nvs_flash_init_partition("ot_storage"));
    ESP_ERROR_CHECK(esp_netif_init());
    ESP_ERROR_CHECK(esp_event_loop_create_default());
    ESP_ERROR_CHECK(esp_vfs_eventfd_register(&eventfd_config));

    s_control_out = xQueueCreate(CONTROL_DEPTH, sizeof(control_frame_t));
    if (s_control_out == NULL) {
        ESP_LOGE(TAG, "control queue allocation failed");
        abort();
    }

    (void)start_ethernet();
#ifdef FABRIC_MG24_OTA
    if (!mg24_boot(esp_app_get_description()->app_elf_sha256, esp_reset_reason() == ESP_RST_SW)) {
        ESP_LOGW(TAG, "MG24 recovery only: %s", mg24_status());
        ESP_ERROR_CHECK(management_start(true));
        return;
    }
#endif

    static esp_openthread_config_t config = {
        .netif_config = {0},
        .platform_config = {
            .radio_config = SLZB_OPENTHREAD_RADIO_CONFIG(),
            .host_config = SLZB_OPENTHREAD_HOST_CONFIG(),
            .port_config = SLZB_OPENTHREAD_PORT_CONFIG(),
        },
    };

#if SLZB_BOARD_U
    /* ESP-IDF's OpenThread UART wrapper preserves, but does not assign, the
     * hardware-flow pins. Route them before it installs the driver. */
    ESP_ERROR_CHECK(uart_set_pin(SLZB_UART_PORT, SLZB_UART_TX_PIN,
                                 SLZB_UART_RX_PIN, SLZB_UART_RTS_PIN,
                                 SLZB_UART_CTS_PIN));
#endif
    ESP_ERROR_CHECK(esp_openthread_start(&config));
    // The OT worker already runs. Keep its tasklets (including durable
    // restore) suspended until the transport and its pinned peer are ready.
    if (!esp_openthread_lock_acquire(portMAX_DELAY)) {
        abort();
    }
#ifdef FABRIC_MG24_OTA
    uint8_t eui[8];
    otInstance *instance = esp_openthread_get_instance();
    otPlatRadioGetIeeeEui64(instance, eui);
    if (!mg24_identify(eui, otPlatRadioGetVersionString(instance))) {
        esp_openthread_lock_release();
        esp_restart(); // Durable CHECKING marker enters recovery on next boot.
    }
#endif
    ESP_LOGI(TAG, "OT locked, starting raw radio");
    ziggurat_glue_start();
    ESP_LOGI(TAG, "glue=%d radio=%d", ziggurat_glue_started(), otPlatRadioIsEnabled(esp_openthread_get_instance()));
    ESP_ERROR_CHECK(ziggurat_glue_started() && otPlatRadioIsEnabled(esp_openthread_get_instance())
                        ? ESP_OK : ESP_ERR_INVALID_STATE);
    uint32_t baud;
    uart_hw_flowcontrol_t flow;
    ESP_ERROR_CHECK(uart_get_baudrate(SLZB_UART_PORT, &baud));
    ESP_ERROR_CHECK(uart_get_hw_flow_ctrl(SLZB_UART_PORT, &flow));
    ESP_LOGI(TAG, "raw radio ready uart=%u baud=%lu cts_rts=%d",
             (unsigned)SLZB_UART_PORT, (unsigned long)baud, flow == UART_HW_FLOWCTRL_CTS_RTS);
    ESP_ERROR_CHECK(secure_zloe_start());
    ESP_LOGI(TAG, "transport ready");
    ESP_ERROR_CHECK(management_start(false));
    ESP_LOGI(TAG, "main stack minimum free=%u", (unsigned)uxTaskGetStackHighWaterMark(NULL));
    esp_openthread_lock_release();
#if SLZB_BOARD_U
    ESP_LOGI(TAG, "autonomous stack started; U profile uses W5500 and 460800 RTS/CTS Spinel");
#else
    ESP_LOGI(TAG, "autonomous stack started; non-U profile uses LAN8720 and no UART flow control");
#endif
}
