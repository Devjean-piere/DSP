import json
import subprocess

raw = subprocess.run(["pw-dump"], capture_output=True, text=True, check=True).stdout
objects = json.loads(raw)

nodes = {}
ports = {}
links = []

for obj in objects:
    obj_type = obj.get("type")
    obj_id = obj.get("id")
    info = obj.get("info", {})
    props = info.get("props", {})

    if obj_type == "PipeWire:Interface:Node":
        nodes[obj_id] = props.get("node.name", f"node-{obj_id}")
    elif obj_type == "PipeWire:Interface:Port":
        ports[obj_id] = {
            "node_id": props.get("node.id"),
            "name": props.get("port.name", f"port-{obj_id}"),
            "channel": props.get("audio.channel"),
        }
    elif obj_type == "PipeWire:Interface:Link":
        links.append({
            "link_id": obj_id,
            "out_node": info.get("output-node-id"),
            "out_port": info.get("output-port-id"),
            "in_node": info.get("input-node-id"),
            "in_port": info.get("input-port-id"),
        })

for link in links:
    out_node_name = nodes.get(link["out_node"], f"node-{link['out_node']}")
    out_port_name = ports.get(link["out_port"], {}).get("name", f"port-{link['out_port']}")
    in_node_name = nodes.get(link["in_node"], f"node-{link['in_node']}")
    in_port_name = ports.get(link["in_port"], {}).get("name", f"port-{link['in_port']}")

    print(
        f"Link {link['link_id']}: "
        f"{out_node_name}:{out_port_name} -> {in_node_name}:{in_port_name}"
    )