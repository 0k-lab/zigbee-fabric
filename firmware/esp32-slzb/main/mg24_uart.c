// U r1.73 only. Never share UART1 with a running OpenThread driver.
#include "mg24.h"
#include "esp_ot_config.h"
#include "driver/gpio.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

enum { BSL = 16, RESET = 21 };
static bool installed;

static bool open_drain(int pin, int level)
{
    return gpio_set_level(pin, level) == ESP_OK &&
           gpio_set_direction(pin, GPIO_MODE_INPUT_OUTPUT_OD) == ESP_OK &&
           gpio_set_pull_mode(pin, GPIO_PULLUP_ONLY) == ESP_OK;
}

bool mg24_reset(bool loader)
{
    const gpio_config_t pins = {
        .pin_bit_mask = (1ULL << BSL) | (1ULL << RESET) |
                        (1ULL << SLZB_UART_RTS_PIN) | (1ULL << SLZB_UART_CTS_PIN),
        .mode = GPIO_MODE_INPUT, .pull_up_en = GPIO_PULLUP_ENABLE
    };
    if (uart_is_driver_installed(SLZB_UART_PORT) || gpio_config(&pins) != ESP_OK)
        return false;
    if (loader) {
        const uart_config_t config = {
            .baud_rate = 115200, .data_bits = UART_DATA_8_BITS,
            .parity = UART_PARITY_DISABLE, .stop_bits = UART_STOP_BITS_1,
            .flow_ctrl = UART_HW_FLOWCTRL_DISABLE, .source_clk = UART_SCLK_DEFAULT
        };
        if (uart_param_config(SLZB_UART_PORT, &config) != ESP_OK ||
            uart_set_pin(SLZB_UART_PORT, SLZB_UART_TX_PIN, SLZB_UART_RX_PIN, -1, -1) != ESP_OK ||
            uart_driver_install(SLZB_UART_PORT, 2048, 0, 0, NULL, 0) != ESP_OK)
            return false;
        installed = true;
    }
    if (!open_drain(BSL, !loader)) return false;
    vTaskDelay(pdMS_TO_TICKS(10));
    if (!open_drain(RESET, 0)) return false;
    vTaskDelay(pdMS_TO_TICKS(60));
    if (loader && uart_flush_input(SLZB_UART_PORT) != ESP_OK) return false;
    if (gpio_set_direction(RESET, GPIO_MODE_INPUT) != ESP_OK) return false;
    vTaskDelay(pdMS_TO_TICKS(100));
    return open_drain(BSL, 1);
}

void mg24_release(void)
{
    gpio_set_direction(BSL, GPIO_MODE_INPUT);
    gpio_set_direction(RESET, GPIO_MODE_INPUT);
    if (installed) {
        uart_driver_delete(SLZB_UART_PORT);
        installed = false;
    }
}

bool mg24_send(const uint8_t *data, size_t len)
{
    return uart_write_bytes(SLZB_UART_PORT, data, len) == (int)len &&
           uart_wait_tx_done(SLZB_UART_PORT, pdMS_TO_TICKS(250)) == ESP_OK;
}

int mg24_receive(unsigned timeout_ms)
{
    uint8_t c;
    return uart_read_bytes(SLZB_UART_PORT, &c, 1, pdMS_TO_TICKS(timeout_ms)) == 1 ? c : -1;
}
