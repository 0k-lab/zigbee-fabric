// Modified for Zigbee Fabric by kricha in 2026.
#pragma once

#include "driver/uart.h"
#include "esp_openthread_types.h"

/* U r1.73 measured: ESP TX18 -> MG24 PA6 RX, ESP RX17 <- PA5 TX, ESP RTS14 ->
 * MG24 PB1 CTS, ESP CTS15 <- PB0 RTS. The alternate non-U profile keeps its
 * verified two-wire GPIO5/GPIO17 path. */
#if SLZB_BOARD_U
#define SLZB_UART_PORT UART_NUM_1
#define SLZB_UART_BAUD 460800
#define SLZB_UART_FLOW UART_HW_FLOWCTRL_CTS_RTS
#define SLZB_UART_RX_THRESH 64
#define SLZB_UART_RX_PIN 17
#define SLZB_UART_TX_PIN 18
#define SLZB_UART_RTS_PIN 14
#define SLZB_UART_CTS_PIN 15
#else
#define SLZB_UART_PORT UART_NUM_1
#define SLZB_UART_BAUD 115200
#define SLZB_UART_FLOW UART_HW_FLOWCTRL_DISABLE
#define SLZB_UART_RX_THRESH 0
#define SLZB_UART_RX_PIN 5
#define SLZB_UART_TX_PIN 17
#endif

#define SLZB_OPENTHREAD_RADIO_CONFIG()                         \
    {                                                         \
        .radio_mode = RADIO_MODE_UART_RCP,                    \
        .radio_uart_config = {                                \
            .port = SLZB_UART_PORT,                            \
            .uart_config = {                                  \
                .baud_rate = SLZB_UART_BAUD,                   \
                .data_bits = UART_DATA_8_BITS,                \
                .parity = UART_PARITY_DISABLE,                \
                .stop_bits = UART_STOP_BITS_1,                \
                .flow_ctrl = SLZB_UART_FLOW,                   \
                .rx_flow_ctrl_thresh = SLZB_UART_RX_THRESH,   \
                .source_clk = UART_SCLK_DEFAULT,              \
            },                                                \
            .rx_pin = SLZB_UART_RX_PIN,                        \
            .tx_pin = SLZB_UART_TX_PIN,                        \
        },                                                    \
    }

#define SLZB_OPENTHREAD_HOST_CONFIG()                          \
    {                                                         \
        .host_connection_mode = HOST_CONNECTION_MODE_NONE,   \
    }

#define SLZB_OPENTHREAD_PORT_CONFIG()                          \
    {                                                         \
        .storage_partition_name = "ot_storage",             \
        .netif_queue_size = 16,                               \
        .task_queue_size = 16,                                \
    }
