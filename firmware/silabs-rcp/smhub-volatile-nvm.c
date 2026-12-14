#include <stdint.h>
#include <string.h>

#include "nvm3_default.h"

#define PAGE_SIZE NVM3_MIN_PAGE_SIZE

_Alignas(PAGE_SIZE) static uint8_t storage[4 * PAGE_SIZE];

static sl_status_t open_store(nvm3_HalPtr_t address, size_t size)
{
  return address == storage && size == sizeof(storage) ? SL_STATUS_OK : SL_STATUS_NVM3_INVALID_ADDR;
}

static void close_store(void)
{
}

static void set_access(nvm3_HalNvmAccessCode_t access)
{
  (void)access;
}

static sl_status_t get_info(nvm3_HalInfo_t *info)
{
  *info = (nvm3_HalInfo_t){
    .writeSize = NVM3_HAL_WRITE_SIZE_32,
    .memoryMapped = 1,
    .pageSize = PAGE_SIZE,
  };
  return SL_STATUS_OK;
}

static bool valid_words(nvm3_HalPtr_t address, size_t words)
{
  uintptr_t offset = (uintptr_t)address - (uintptr_t)storage;
  return offset <= sizeof(storage) && offset % sizeof(uint32_t) == 0
         && words <= (sizeof(storage) - offset) / sizeof(uint32_t);
}

static sl_status_t erase_page(nvm3_HalPtr_t address)
{
  if ((uintptr_t)address % PAGE_SIZE != 0 || !valid_words(address, PAGE_SIZE / sizeof(uint32_t))) {
    return SL_STATUS_NVM3_INVALID_ADDR;
  }
  memset(address, 0xFF, PAGE_SIZE);
  return SL_STATUS_OK;
}

static sl_status_t read_words(nvm3_HalPtr_t address, void *dst, size_t words)
{
  if (!valid_words(address, words)) {
    return SL_STATUS_NVM3_INVALID_ADDR;
  }
  memcpy(dst, address, words * sizeof(uint32_t));
  return SL_STATUS_OK;
}

static sl_status_t write_words(nvm3_HalPtr_t address, const void *src, size_t words)
{
  if (!valid_words(address, words)) {
    return SL_STATUS_NVM3_INVALID_ADDR;
  }
  uint8_t *output = address;
  const uint8_t *input = src;
  size_t bytes = words * sizeof(uint32_t);
  for (size_t i = 0; i < bytes; i++) {
    if ((output[i] & input[i]) != input[i]) {
      return SL_STATUS_FLASH_PROGRAM_FAILED;
    }
  }
  memcpy(output, input, bytes);
  return SL_STATUS_OK;
}

void smhub_use_volatile_nvm(void)
{
  static const nvm3_HalHandle_t ram_hal = {
    .open = open_store,
    .close = close_store,
    .getInfo = get_info,
    .access = set_access,
    .pageErase = erase_page,
    .readWords = read_words,
    .writeWords = write_words,
  };

  // Install the RAM backend before sl_main_init opens the default NVM3 instance.
  memset(storage, 0xFF, sizeof(storage));
  nvm3_defaultInit->nvmAdr = storage;
  nvm3_defaultInit->nvmSize = sizeof(storage);
  nvm3_defaultInit->halHandle = &ram_hal;
}
