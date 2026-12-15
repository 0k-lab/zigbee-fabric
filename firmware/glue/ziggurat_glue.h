/* Modified for Zigbee Fabric by kricha in 2026. */
/* Glue between the Ziggurat staticlib (ziggurat.h) and ESP-IDF OpenThread. */

#ifndef ZIGGURAT_GLUE_H_
#define ZIGGURAT_GLUE_H_

#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Start once the host owns the OpenThread instance. Idempotent on success. */
void ziggurat_glue_start(void);
bool ziggurat_glue_started(void);

#ifdef __cplusplus
}
#endif

#endif /* ZIGGURAT_GLUE_H_ */
