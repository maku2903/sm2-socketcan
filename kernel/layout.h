// SPDX-License-Identifier: (GPL-2.0-only OR MIT)
#include <linux/can/dev.h>
#include <linux/can/error.h>
#include <linux/usb.h>
#include <linux/kthread.h>
#include <linux/delay.h>

#define FIELD(key, type, member) enum { key = __builtin_offsetof(struct type, member) }
FIELD(SM_PRIV, net_device, priv);
FIELD(SM_OPS, net_device, netdev_ops);
FIELD(SM_PORT, net_device, dev_port);
FIELD(SM_PARENT, net_device, dev.parent);
FIELD(SM_QUEUE, net_device, _tx);
FIELD(SM_RX_PACKETS, net_device, stats.rx_packets);
FIELD(SM_RX_BYTES, net_device, stats.rx_bytes);
FIELD(SM_RX_DROP, net_device, stats.rx_dropped);
FIELD(SM_RX_ERRORS, net_device, stats.rx_errors);
FIELD(SM_TX_PACKETS, net_device, stats.tx_packets);
FIELD(SM_TX_BYTES, net_device, stats.tx_bytes);
FIELD(SM_TX_DROP, net_device, stats.tx_dropped);
FIELD(SM_TX_ERRORS, net_device, stats.tx_errors);
FIELD(SM_OPEN, net_device_ops, ndo_open);
FIELD(SM_STOP, net_device_ops, ndo_stop);
FIELD(SM_XMIT, net_device_ops, ndo_start_xmit);
FIELD(SM_RATES, can_priv, bitrate_const);
FIELD(SM_COUNT, can_priv, bitrate_const_cnt);
FIELD(SM_BITRATE, can_priv, bittiming.bitrate);
FIELD(SM_MODE, can_priv, ctrlmode);
FIELD(SM_SUPPORTED, can_priv, ctrlmode_supported);
FIELD(SM_FLAGS, net_device, flags);
FIELD(SM_STATE, can_priv, state);
FIELD(SM_DATA, sk_buff, data);
enum {
 SM_OPS_SIZE = sizeof(struct net_device_ops),
 SM_CAN_SIZE = sizeof(struct can_priv),
 SM_ACTIVE = CAN_STATE_ERROR_ACTIVE,
 SM_STOPPED = CAN_STATE_STOPPED,
 SM_BUSY = NETDEV_TX_BUSY,
 SM_LISTEN = CAN_CTRLMODE_LISTENONLY,
 SM_LOOP = CAN_CTRLMODE_LOOPBACK,
 SM_ONESHOT = CAN_CTRLMODE_ONE_SHOT,
 SM_ECHO = IFF_ECHO,
 SM_TX_TIMEOUT = CAN_ERR_TX_TIMEOUT,
};

#include <linux/ethtool.h>
FIELD(SM_ETHTOOL, net_device, ethtool_ops);
FIELD(SM_DRVINFO, ethtool_ops, get_drvinfo);
FIELD(SM_SSET, ethtool_ops, get_sset_count);
FIELD(SM_STRINGS, ethtool_ops, get_strings);
FIELD(SM_STATS, ethtool_ops, get_ethtool_stats);
FIELD(SM_DRIVER, ethtool_drvinfo, driver);
FIELD(SM_FW, ethtool_drvinfo, fw_version);
enum {
 SM_ETH_SIZE = sizeof(struct ethtool_ops),
 SM_DRIVER_LEN = sizeof_field(struct ethtool_drvinfo, driver),
 SM_FW_LEN = sizeof_field(struct ethtool_drvinfo, fw_version),
 SM_SS_STATS = ETH_SS_STATS,
 SM_STR_LEN = ETH_GSTRING_LEN,
};
