from specs import Node


async def test_requests(node: Node) -> int:
    pass



async def replicate():
    node_a = Node(name="foo").init(size=100)
    assert node_a.active_library
    a_content = await test_requests(node_a)
    node_b = Node(name="bar")

    node_a_code = await node_a.advertise()

    match await node_b.listen():
        case [one]:
            assert one.name == node_a.active_library.name
            await node_b.replicate(origin=one, code=node_a_code)
            b_content = await test_requests(node_b)
            assert a_content == b_content
            
        case _:
            raise Exception("listen() or advertise() does not work")
            